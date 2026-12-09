import { cupDatasets, type CupDataset } from 'virtual:cup-data';
import { computeCupStandings, type CupStandingsSummary, type RaceArchiveEntry } from '../cup-aggregator/aggregate';
import type { EventSourceLike } from './firebaseRtdbAdapter';
import {
  isRecord,
  normalizeCupConfig,
  normalizeEventResult,
  parseCupConfig,
  parseEventResult,
} from './parsers';
import { parseRtdbSseEvent } from './rtdbNormalize';
import { buildRtdbEndpointUrl } from './rtdbUrl';

/**
 * Active Cup data source mode.
 */
export type CupDataSourceMode = 'firebase' | 'static';

/**
 * Aggregated Cup season dataset compatible with `virtual:cup-data`.
 */
export interface LoadedCupDataset {
  readonly cupId: string;
  readonly summary: CupStandingsSummary;
}

export type { CupDataset };

/**
 * Callback hooks invoked by a {@link CupFeedAdapter} as `/cups` updates arrive.
 */
export interface CupFeedCallbacks {
  /**
   * Invoked with the full sorted list of valid Cup datasets after each snapshot or delta.
   */
  readonly onDatasets: (datasets: readonly LoadedCupDataset[]) => void;
  /**
   * Invoked when the underlying transport connects or errors/disconnects.
   */
  readonly onConnectionChange: (connected: boolean) => void;
}

/**
 * Transport abstraction supplying Cup season datasets (Firebase RTDB SSE or static build data).
 */
export interface CupFeedAdapter {
  /**
   * Subscribes to Cup dataset updates and returns an idempotent unsubscribe function.
   */
  subscribe(callbacks: CupFeedCallbacks): () => void;
}

/**
 * Configuration options for {@link FirebaseCupAdapter}.
 */
export interface FirebaseCupAdapterOptions {
  readonly rtdbUrl: string;
  readonly createEventSource?: (url: string) => EventSourceLike;
}

function applyPatchToRecord(
  base: Record<string, unknown>,
  patch: Record<string, unknown>,
): Record<string, unknown> {
  const retainedEntries = Object.entries(base).filter(([key]) => !(key in patch));
  const updatedEntries = Object.entries(patch).filter(
    ([, value]) => value !== null && value !== undefined,
  );
  return Object.fromEntries([...retainedEntries, ...updatedEntries]);
}

function applyLeafUpdate(current: unknown, data: unknown, isPut: boolean): unknown {
  if (isPut) {
    return data;
  }
  if (!isRecord(data)) {
    return current;
  }
  return applyPatchToRecord(isRecord(current) ? current : {}, data);
}

function updateAtPath(
  current: unknown,
  segments: readonly string[],
  data: unknown,
  isPut: boolean,
): unknown {
  const [head, ...tail] = segments;
  if (head === undefined) {
    return applyLeafUpdate(current, data, isPut);
  }
  const base = isRecord(current) ? current : {};
  const updatedChild = updateAtPath(base[head], tail, data, isPut);
  if (updatedChild === null || updatedChild === undefined) {
    return Object.fromEntries(Object.entries(base).filter(([key]) => key !== head));
  }
  return { ...base, [head]: updatedChild };
}

/**
 * Applies an RTDB SSE `put` or `patch` event against an immutable `/cups` JSON tree snapshot.
 */
export function applyRtdbTreeEvent(
  tree: Record<string, unknown>,
  path: string,
  data: unknown,
  isPut: boolean,
): Record<string, unknown> {
  const segments = path.split('/').filter((segment) => segment.length > 0);
  const updated = updateAtPath(tree, segments, data, isPut);
  return isRecord(updated) ? updated : {};
}

function parseCupRaces(rawRaces: unknown): readonly RaceArchiveEntry[] | null {
  if (rawRaces === undefined || rawRaces === null) {
    return [];
  }
  if (!isRecord(rawRaces)) {
    return null;
  }
  return Object.entries(rawRaces)
    .map(([raceSlug, rawRace]) => {
      const result = parseEventResult(normalizeEventResult(rawRace));
      return result !== null ? { raceSlug, result } : null;
    })
    .filter((entry): entry is RaceArchiveEntry => entry !== null);
}

function parseSingleCupRecord(rawCup: unknown): LoadedCupDataset | null {
  if (!isRecord(rawCup)) {
    return null;
  }
  const config = parseCupConfig(normalizeCupConfig(rawCup.config));
  const races = parseCupRaces(rawCup.races);
  if (config === null || races === null) {
    return null;
  }
  return {
    cupId: config.cupId,
    summary: computeCupStandings(config, races),
  };
}

function compareCodePoint(a: string, b: string): number {
  if (a < b) {
    return -1;
  }
  return a > b ? 1 : 0;
}

/**
 * Parses, validates, aggregates, and deterministically sorts all valid cups in a `/cups` tree.
 */
export function parseCupDatasetsFromTree(
  tree: Record<string, unknown>,
): readonly LoadedCupDataset[] {
  return Object.values(tree)
    .map((rawCup) => parseSingleCupRecord(rawCup))
    .filter((dataset): dataset is LoadedCupDataset => dataset !== null)
    .toSorted((a, b) => compareCodePoint(a.cupId, b.cupId));
}

/**
 * {@link CupFeedAdapter} streaming `/cups.json` from Firebase RTDB via native `EventSource` SSE.
 */
export class FirebaseCupAdapter implements CupFeedAdapter {
  private readonly streamUrl: string;
  private readonly createEventSource: (url: string) => EventSourceLike;

  /**
   * Creates an RTDB Server-Sent Events adapter targeting `/cups.json` on `options.rtdbUrl`.
   */
  public constructor(options: FirebaseCupAdapterOptions) {
    this.streamUrl = buildRtdbEndpointUrl(options.rtdbUrl, '/cups.json');
    this.createEventSource = options.createEventSource ?? ((url) => new EventSource(url));
  }

  /**
   * Subscribes to RTDB `put` and `patch` SSE events on `/cups.json`.
   */
  public subscribe(callbacks: CupFeedCallbacks): () => void {
    const source = this.createEventSource(this.streamUrl);
    let tree: Record<string, unknown> = {};

    const handleStreamEvent = (isPut: boolean) => (event: Event): void => {
      const parsed = parseRtdbSseEvent(event);
      if (parsed === null) {
        return;
      }
      tree = applyRtdbTreeEvent(tree, parsed.path, parsed.data, isPut);
      callbacks.onDatasets(parseCupDatasetsFromTree(tree));
    };

    source.addEventListener('open', () => {
      callbacks.onConnectionChange(true);
    });
    source.addEventListener('error', () => {
      callbacks.onConnectionChange(false);
    });
    source.addEventListener('put', handleStreamEvent(true));
    source.addEventListener('patch', handleStreamEvent(false));

    return (): void => {
      source.close();
    };
  }
}

/**
 * {@link CupFeedAdapter} serving build-time precomputed `virtual:cup-data` datasets synchronously.
 */
export class StaticCupAdapter implements CupFeedAdapter {
  private readonly datasets: readonly LoadedCupDataset[];

  /**
   * Creates a static Cup adapter backed by `datasets` (defaults to `virtual:cup-data`).
   */
  public constructor(datasets: readonly LoadedCupDataset[] = cupDatasets) {
    this.datasets = datasets;
  }

  /**
   * Emits the static Cup datasets immediately and returns a no-op unsubscribe callback.
   */
  public subscribe(callbacks: CupFeedCallbacks): () => void {
    callbacks.onConnectionChange(true);
    callbacks.onDatasets(this.datasets);
    return (): void => undefined;
  }
}
