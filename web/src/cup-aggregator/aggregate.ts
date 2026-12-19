import type { CupConfig } from '../generated/CupConfig';
import type { EventResult } from '../generated/EventResult';
import type { OverallStanding } from '../generated/OverallStanding';
import type { PilotUid } from '../generated/PilotUid';

/**
 * Archived race event entry paired with its stable route slug.
 */
export interface RaceArchiveEntry {
  readonly raceSlug: string;
  readonly result: EventResult;
}

/**
 * Calculated Cup points for a single pilot in a single race.
 */
export interface RaceScoreBreakdown {
  readonly rankPoints: number;
  readonly ttBonusPoints: number;
  readonly totalRacePoints: number;
}

/**
 * Per-round Cup breakdown entry attached to a pilot's season standing.
 */
export interface PilotRaceBreakdown extends RaceScoreBreakdown {
  readonly raceSlug: string;
  readonly eventId: string;
  readonly eventTitle: string;
  readonly overallRank: number;
  readonly timeTrialRank: number;
  readonly counted: boolean;
}

/**
 * Result of splitting race scores into counted and dropped sets.
 */
export interface CountedScoreSelection {
  readonly counted: readonly number[];
  readonly dropped: readonly number[];
}

/**
 * Aggregated season standing row for one pilot.
 */
export interface CupPilotStanding {
  readonly rank: number;
  readonly pilotKey: string;
  readonly pilotName: string;
  readonly uid: PilotUid | null;
  readonly countedPoints: number;
  readonly rawPoints: number;
  readonly racesEntered: number;
  readonly droppedRacesCount: number;
  readonly finishRankHistogram: readonly number[];
  readonly mostRecentRank: number | null;
  readonly raceResults: readonly PilotRaceBreakdown[];
}

/**
 * Complete static Cup standings summary for a season.
 */
export interface CupStandingsSummary {
  readonly config: CupConfig;
  readonly races: readonly RaceArchiveEntry[];
  readonly standings: readonly CupPilotStanding[];
}

interface RawPilotRaceEntry {
  readonly key: string;
  readonly pilotName: string;
  readonly uid: PilotUid | null;
  readonly breakdown: Omit<PilotRaceBreakdown, 'counted'>;
}

function normalizePilotName(pilotName: string): string {
  return pilotName.trim().toLowerCase();
}

function normalizeAliasTarget(raw: string | undefined): string | null {
  if (raw === undefined) {
    return null;
  }
  const trimmed = raw.trim();
  return trimmed.length > 0 ? trimmed : null;
}

function findNameAlias(
  pilotName: string,
  aliases: Readonly<Record<string, string | undefined>>,
): string | null {
  const targetKey = normalizePilotName(pilotName);
  const match = Object.entries(aliases).find(
    ([key, target]) =>
      normalizePilotName(key) === targetKey && normalizeAliasTarget(target) !== null,
  );
  return match !== undefined ? normalizeAliasTarget(match[1]) : null;
}

function matchPilotAlias(
  pilotName: string,
  uid: PilotUid | null,
  aliases: Readonly<Record<string, string | undefined>> | undefined,
): string | null {
  if (aliases === undefined) {
    return null;
  }
  const uidTarget = uid !== null ? normalizeAliasTarget(aliases[`uid:${uid}`]) : null;
  if (uidTarget !== null) {
    return uidTarget;
  }
  return findNameAlias(pilotName, aliases);
}

/**
 * Resolves a pilot's canonical display name via `uid:<id>` or case-insensitive trimmed name aliases.
 */
export function resolveCanonicalPilot(
  pilotName: string,
  uid: PilotUid | null,
  aliases: Readonly<Record<string, string | undefined>> | undefined,
): string {
  return matchPilotAlias(pilotName, uid, aliases) ?? pilotName;
}

function compareCodePoint(a: string, b: string): number {
  if (a < b) {
    return -1;
  }
  return a > b ? 1 : 0;
}

function sortRacesChronologically(races: readonly RaceArchiveEntry[]): readonly RaceArchiveEntry[] {
  return races.toSorted((a, b) => {
    const timeDiff = a.result.completedAt - b.result.completedAt;
    return timeDiff !== 0 ? timeDiff : compareCodePoint(a.raceSlug, b.raceSlug);
  });
}

/**
 * Builds a deterministic pilot identity key preferring numeric `uid` when available.
 */
export function pilotIdentityKey(pilotName: string, uid: PilotUid | null): string {
  if (uid !== null) {
    return `uid:${uid}`;
  }
  return `name:${normalizePilotName(pilotName)}`;
}

/**
 * Computes Cup points earned by one overall standing entry under `config`.
 */
export function pointsForRaceStanding(
  config: CupConfig,
  standing: OverallStanding,
): RaceScoreBreakdown {
  const rankIdx = standing.overallRank - 1;
  const tablePoints = rankIdx >= 0 ? config.pointsByOverallRank[rankIdx] : undefined;
  const rankPoints = tablePoints ?? config.participationPoints;
  const ttBonusPoints = standing.timeTrialRank === 1 ? config.timeTrialFirstBonus : 0;
  return {
    rankPoints,
    ttBonusPoints,
    totalRacePoints: rankPoints + ttBonusPoints,
  };
}

function selectCountedIndexSet(
  scores: readonly number[],
  dropWorstNRaces: number,
  totalSeasonRaces: number,
): ReadonlySet<number> {
  const effectiveTotal = Math.max(totalSeasonRaces, scores.length);
  if (dropWorstNRaces <= 0 || effectiveTotal <= dropWorstNRaces) {
    return new Set(scores.map((_, idx) => idx));
  }
  const maxCounted = effectiveTotal - dropWorstNRaces;
  if (scores.length <= maxCounted) {
    return new Set(scores.map((_, idx) => idx));
  }
  const rankedIndices = scores
    .map((score, index) => ({ score, index }))
    .toSorted((a, b) => (b.score !== a.score ? b.score - a.score : a.index - b.index))
    .slice(0, maxCounted)
    .map((item) => item.index);
  return new Set(rankedIndices);
}

/**
 * Splits a list of race scores into counted and dropped scores under `dropWorstNRaces`.
 */
export function selectCountedScores(
  scores: readonly number[],
  dropWorstNRaces: number,
  totalSeasonRaces: number = scores.length,
): CountedScoreSelection {
  const countedIndices = selectCountedIndexSet(scores, dropWorstNRaces, totalSeasonRaces);
  return {
    counted: scores.filter((_, idx) => countedIndices.has(idx)),
    dropped: scores.filter((_, idx) => !countedIndices.has(idx)),
  };
}

function buildHistogram(ranks: readonly number[]): readonly number[] {
  const maxRank = ranks.reduce((max, rank) => Math.max(max, rank), 0);
  return Array.from({ length: maxRank }, (_, idx) => {
    const targetRank = idx + 1;
    return ranks.filter((rank) => rank === targetRank).length;
  });
}

function compareHistograms(a: readonly number[], b: readonly number[]): number {
  const len = Math.max(a.length, b.length);
  const diffIndex = Array.from({ length: len }, (_, idx) => idx).find(
    (idx) => (a[idx] ?? 0) !== (b[idx] ?? 0),
  );
  if (diffIndex === undefined) {
    return 0;
  }
  return (b[diffIndex] ?? 0) - (a[diffIndex] ?? 0);
}

function rankInRace(pilot: CupPilotStanding, raceSlug: string): number {
  const found = pilot.raceResults.find((entry) => entry.raceSlug === raceSlug);
  return found !== undefined ? found.overallRank : Number.POSITIVE_INFINITY;
}

function compareMostRecentRank(
  a: CupPilotStanding,
  b: CupPilotStanding,
  raceSlugsNewestFirst: readonly string[],
): number {
  const differingSlug = raceSlugsNewestFirst.find(
    (slug) => rankInRace(a, slug) !== rankInRace(b, slug),
  );
  if (differingSlug === undefined) {
    return 0;
  }
  return rankInRace(a, differingSlug) - rankInRace(b, differingSlug);
}

function compareCupPilots(
  a: CupPilotStanding,
  b: CupPilotStanding,
  raceSlugsNewestFirst: readonly string[],
): number {
  if (b.countedPoints !== a.countedPoints) {
    return b.countedPoints - a.countedPoints;
  }
  const histogramDiff = compareHistograms(a.finishRankHistogram, b.finishRankHistogram);
  if (histogramDiff !== 0) {
    return histogramDiff;
  }
  const recentDiff = compareMostRecentRank(a, b, raceSlugsNewestFirst);
  if (recentDiff !== 0) {
    return recentDiff;
  }
  return compareCodePoint(a.pilotName, b.pilotName);
}

function buildNameToUidMap(races: readonly RaceArchiveEntry[]): ReadonlyMap<string, PilotUid> {
  const entries = races.flatMap((race) =>
    race.result.overallStandings
      .filter((standing): standing is OverallStanding & { readonly uid: PilotUid } => standing.uid !== null)
      .map((standing): readonly [string, PilotUid] => [
        normalizePilotName(standing.pilotName),
        standing.uid,
      ]),
  );
  return new Map(entries);
}

function collectAliasedCanonicalNames(
  races: readonly RaceArchiveEntry[],
  aliases: Readonly<Record<string, string | undefined>> | undefined,
  nameToUid: ReadonlyMap<string, PilotUid>,
): ReadonlySet<string> {
  if (aliases === undefined) {
    return new Set();
  }
  const names = races.flatMap((race) =>
    race.result.overallStandings
      .map((standing) => {
        const uid = standing.uid ?? nameToUid.get(normalizePilotName(standing.pilotName)) ?? null;
        return matchPilotAlias(standing.pilotName, uid, aliases);
      })
      .filter((target): target is string => target !== null)
      .map(normalizePilotName),
  );
  return new Set(names);
}

function resolveEntryIdentity(
  standing: OverallStanding,
  canonicalName: string,
  effectiveUid: PilotUid | null,
  aliasedNames: ReadonlySet<string>,
): { readonly key: string; readonly uid: PilotUid | null } {
  const normalizedCanonical = normalizePilotName(canonicalName);
  if (aliasedNames.has(normalizedCanonical)) {
    return { key: `name:${normalizedCanonical}`, uid: standing.uid };
  }
  return { key: pilotIdentityKey(standing.pilotName, effectiveUid), uid: effectiveUid };
}

function extractRawEntries(
  config: CupConfig,
  races: readonly RaceArchiveEntry[],
): readonly RawPilotRaceEntry[] {
  const nameToUid = buildNameToUidMap(races);
  const aliasedNames = collectAliasedCanonicalNames(races, config.pilotAliases, nameToUid);
  return races.flatMap((race) =>
    race.result.overallStandings.map((standing) => {
      const score = pointsForRaceStanding(config, standing);
      const effectiveUid =
        standing.uid ?? nameToUid.get(normalizePilotName(standing.pilotName)) ?? null;
      const canonicalName = resolveCanonicalPilot(
        standing.pilotName,
        effectiveUid,
        config.pilotAliases,
      );
      const identity = resolveEntryIdentity(standing, canonicalName, effectiveUid, aliasedNames);
      return {
        key: identity.key,
        pilotName: canonicalName,
        uid: identity.uid,
        breakdown: {
          raceSlug: race.raceSlug,
          eventId: race.result.event.eventId,
          eventTitle: race.result.event.title,
          overallRank: standing.overallRank,
          timeTrialRank: standing.timeTrialRank,
          rankPoints: score.rankPoints,
          ttBonusPoints: score.ttBonusPoints,
          totalRacePoints: score.totalRacePoints,
        },
      };
    }),
  );
}

function buildPilotStanding(
  key: string,
  entries: readonly RawPilotRaceEntry[],
  config: CupConfig,
  totalSeasonRaces: number,
): CupPilotStanding {
  const scores = entries.map((entry) => entry.breakdown.totalRacePoints);
  const countedSet = selectCountedIndexSet(scores, config.dropWorstNRaces, totalSeasonRaces);
  const raceResults: readonly PilotRaceBreakdown[] = entries.map((entry, idx) => ({
    ...entry.breakdown,
    counted: countedSet.has(idx),
  }));
  const countedPoints = raceResults
    .filter((row) => row.counted)
    .reduce((sum, row) => sum + row.totalRacePoints, 0);
  const rawPoints = raceResults.reduce((sum, row) => sum + row.totalRacePoints, 0);
  const latestEntry = entries[entries.length - 1];
  return {
    rank: 0,
    pilotKey: key,
    pilotName: latestEntry?.pilotName ?? '',
    uid: latestEntry?.uid ?? null,
    countedPoints,
    rawPoints,
    racesEntered: raceResults.length,
    droppedRacesCount: raceResults.filter((row) => !row.counted).length,
    finishRankHistogram: buildHistogram(raceResults.map((row) => row.overallRank)),
    mostRecentRank: latestEntry?.breakdown.overallRank ?? null,
    raceResults,
  };
}

/**
 * Aggregates multi-race Cup standings purely from `config` and chronological `races`.
 */
export function computeCupStandings(
  config: CupConfig,
  races: readonly RaceArchiveEntry[],
): CupStandingsSummary {
  const sortedRaces = sortRacesChronologically(races);
  const rawEntries = extractRawEntries(config, sortedRaces);
  const grouped = rawEntries.reduce<Readonly<Record<string, readonly RawPilotRaceEntry[]>>>(
    (acc, entry) => ({
      ...acc,
      [entry.key]: [...(acc[entry.key] ?? []), entry],
    }),
    {},
  );
  const raceSlugsNewestFirst = sortedRaces.map((race) => race.raceSlug).toReversed();
  const unsorted = Object.entries(grouped).map(([key, entries]) =>
    buildPilotStanding(key, entries, config, sortedRaces.length),
  );
  const standings = unsorted
    .toSorted((a, b) => compareCupPilots(a, b, raceSlugsNewestFirst))
    .map((pilot, index) => ({ ...pilot, rank: index + 1 }));
  return { config, races: sortedRaces, standings };
}
