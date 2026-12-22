import { cupDatasets, type CupDataset } from 'virtual:cup-data';
import { computeCupStandings, type CupStandingsSummary, type RaceArchiveEntry } from '../cup-aggregator/aggregate';
import {
  isRecord,
  normalizeCupConfig,
  normalizeEventResult,
  parseCupConfig,
  parseEventResult,
} from './parsers';
import { applyRtdbTreeEvent } from './rtdbNormalize';
import { subscribeRtdbSseStream, type RtdbSseTransportOptions } from './rtdbSseStream';
import { buildRtdbEndpointUrl } from './rtdbUrl';

export { applyRtdbTreeEvent };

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
export interface FirebaseCupAdapterOptions extends RtdbSseTransportOptions {
  readonly rtdbUrl: string;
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
 * {@link CupFeedAdapter} streaming `/cups.json` from Firebase RTDB via resilient SSE.
 */
export class FirebaseCupAdapter implements CupFeedAdapter {
  private readonly streamUrl: string;
  private readonly transportOptions: RtdbSseTransportOptions;

  /**
   * Creates an RTDB Server-Sent Events adapter targeting `/cups.json` on `options.rtdbUrl`.
   */
  public constructor(options: FirebaseCupAdapterOptions) {
    this.streamUrl = buildRtdbEndpointUrl(options.rtdbUrl, '/cups.json');
    this.transportOptions = {
      createEventSource: options.createEventSource,
      clock: options.clock,
      stallTimeoutMs: options.stallTimeoutMs,
      baseRetryMs: options.baseRetryMs,
      maxRetryMs: options.maxRetryMs,
      windowTarget: options.windowTarget,
      documentTarget: options.documentTarget,
    };
  }

  /**
   * Subscribes to RTDB `put` and `patch` SSE events on `/cups.json`.
   */
  public subscribe(callbacks: CupFeedCallbacks): () => void {
    let tree: Record<string, unknown> = {};
    return subscribeRtdbSseStream({
      ...this.transportOptions,
      url: this.streamUrl,
      onConnectionChange: (connected) => callbacks.onConnectionChange(connected),
      onData: (path, data, isPut) => {
        tree = applyRtdbTreeEvent(tree, path, data, isPut);
        callbacks.onDatasets(parseCupDatasetsFromTree(tree));
      },
    });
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
