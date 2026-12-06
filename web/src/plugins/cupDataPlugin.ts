import fs from 'node:fs';
import path from 'node:path';
import type { Plugin, ResolvedConfig } from 'vite';
import { isRecord, parseEventResult } from '../adapters/parsers';
import { computeCupStandings, type CupStandingsSummary, type RaceArchiveEntry } from '../cup-aggregator/aggregate';
import type { CupConfig } from '../generated/CupConfig';
import type { EventResult } from '../generated/EventResult';

const VIRTUAL_MODULE_ID = 'virtual:cup-data';
const RESOLVED_VIRTUAL_MODULE_ID = '\0virtual:cup-data';

/**
 * Static Cup dataset emitted into the `virtual:cup-data` module.
 */
export interface LoadedCupDataset {
  readonly cupId: string;
  readonly summary: CupStandingsSummary;
}

function parseNumberArray(value: unknown): number[] | null {
  if (!Array.isArray(value)) {
    return null;
  }
  const items: unknown[] = value;
  if (!items.every((item): item is number => typeof item === 'number' && Number.isFinite(item))) {
    return null;
  }
  return items.map((item) => item);
}

function parseCupConfigScalars(
  raw: Record<string, unknown>,
): Omit<CupConfig, 'pointsByOverallRank'> | null {
  if (
    typeof raw.cupId !== 'string' ||
    typeof raw.title !== 'string' ||
    typeof raw.participationPoints !== 'number' ||
    typeof raw.dropWorstNRaces !== 'number' ||
    typeof raw.timeTrialFirstBonus !== 'number'
  ) {
    return null;
  }
  return {
    cupId: raw.cupId,
    title: raw.title,
    participationPoints: raw.participationPoints,
    dropWorstNRaces: raw.dropWorstNRaces,
    timeTrialFirstBonus: raw.timeTrialFirstBonus,
  };
}

function parseCupConfig(raw: unknown, filePath: string): CupConfig {
  if (!isRecord(raw)) {
    throw new Error(`Invalid CupConfig object in ${filePath}`);
  }
  const scalars = parseCupConfigScalars(raw);
  const parsedPoints = parseNumberArray(raw.pointsByOverallRank);
  if (scalars === null || parsedPoints === null) {
    throw new Error(`Malformed CupConfig fields in ${filePath}`);
  }
  return {
    ...scalars,
    pointsByOverallRank: parsedPoints,
  };
}

function parseRaceFile(raw: unknown, filePath: string): EventResult {
  const parsed = parseEventResult(raw);
  if (parsed === null) {
    throw new Error(`Malformed EventResult fields in ${filePath}`);
  }
  return parsed;
}

function loadRacesFromDir(racesDir: string): readonly RaceArchiveEntry[] {
  if (!fs.existsSync(racesDir)) {
    return [];
  }
  const files = fs
    .readdirSync(racesDir)
    .filter((name) => name.endsWith('.json'))
    .toSorted((a, b) => a.localeCompare(b));
  return files.map((fileName) => {
    const fullPath = path.join(racesDir, fileName);
    const parsed: unknown = JSON.parse(fs.readFileSync(fullPath, 'utf8'));
    return {
      raceSlug: fileName.replace(/\.json$/u, ''),
      result: parseRaceFile(parsed, fullPath),
    };
  });
}

function loadSingleCup(cupDir: string): LoadedCupDataset | null {
  const configPath = path.join(cupDir, 'cup-config.json');
  if (!fs.existsSync(configPath)) {
    return null;
  }
  const parsedConfig: unknown = JSON.parse(fs.readFileSync(configPath, 'utf8'));
  const config = parseCupConfig(parsedConfig, configPath);
  const races = loadRacesFromDir(path.join(cupDir, 'races'));
  return {
    cupId: config.cupId,
    summary: computeCupStandings(config, races),
  };
}

/**
 * Reads and aggregates all Cup seasons from `cupsRootDir` at build/dev time.
 */
export function loadCupDatasetsFromDir(cupsRootDir: string): readonly LoadedCupDataset[] {
  if (!fs.existsSync(cupsRootDir)) {
    return [];
  }
  const entries = fs
    .readdirSync(cupsRootDir, { withFileTypes: true })
    .filter((entry) => entry.isDirectory())
    .map((entry) => entry.name)
    .toSorted((a, b) => a.localeCompare(b));
  return entries
    .map((dirName) => loadSingleCup(path.join(cupsRootDir, dirName)))
    .filter((dataset): dataset is LoadedCupDataset => dataset !== null);
}

/**
 * Vite plugin exposing precomputed static Cup standings via `virtual:cup-data`.
 */
export function cupDataPlugin(): Plugin {
  let rootDir = process.cwd();

  return {
    name: 'velocidrone-cup-data',
    configResolved(config: ResolvedConfig): void {
      rootDir = config.root;
    },
    resolveId(id: string): string | null {
      if (id === VIRTUAL_MODULE_ID) {
        return RESOLVED_VIRTUAL_MODULE_ID;
      }
      return null;
    },
    load(id: string): string | null {
      if (id !== RESOLVED_VIRTUAL_MODULE_ID) {
        return null;
      }
      const cupsRoot = path.resolve(rootDir, '../data/cups');
      const datasets = loadCupDatasetsFromDir(cupsRoot);
      return `export const cupDatasets = ${JSON.stringify(datasets)};`;
    },
  };
}
