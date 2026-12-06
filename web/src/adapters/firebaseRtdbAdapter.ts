import {
  isRecord,
  parseLiveActiveHeat,
  parseLiveBracketState,
  parseLiveEventMeta,
} from './parsers';
import type { RaceFeedAdapter, RaceFeedCallbacks } from './types';

/**
 * Minimal browser EventSource surface required by {@link FirebaseRtdbAdapter}.
 */
export interface EventSourceLike {
  addEventListener(type: string, listener: (event: Event) => void): void;
  close(): void;
}

/**
 * Configuration options for {@link FirebaseRtdbAdapter}.
 */
export interface FirebaseRtdbAdapterOptions {
  readonly rtdbUrl: string;
  readonly createEventSource?: (url: string) => EventSourceLike;
}

function normalizeLiveEndpoint(rtdbUrl: string): string {
  const trimmed = rtdbUrl.replace(/\/+$/u, '');
  return `${trimmed}/live.json`;
}

function parseJsonRecord(rawJson: string): Record<string, unknown> | null {
  try {
    const parsed: unknown = JSON.parse(rawJson);
    return isRecord(parsed) ? parsed : null;
  } catch {
    return null;
  }
}

function parseSseEvent(event: Event): { readonly path: string; readonly data: unknown } | null {
  if (!(event instanceof MessageEvent) || typeof event.data !== 'string') {
    return null;
  }
  const parsed = parseJsonRecord(event.data);
  if (parsed === null || typeof parsed.path !== 'string') {
    return null;
  }
  return { path: parsed.path, data: parsed.data };
}

const NUMERIC_KEY_RE = /^(?:0|[1-9]\d*)$/u;

function orNull(value: unknown): unknown {
  return value === undefined ? null : value;
}

function normalizeRtdbArray(value: unknown): unknown {
  if (value === undefined || value === null) {
    return [];
  }
  if (Array.isArray(value)) {
    return value;
  }
  if (!isRecord(value)) {
    return value;
  }
  const entries = Object.entries(value);
  if (!entries.every(([key]) => NUMERIC_KEY_RE.test(key))) {
    return value;
  }
  return entries
    .toSorted(([keyA], [keyB]) => Number(keyA) - Number(keyB))
    .map(([, item]) => item);
}

function normalizeArrayItems(
  value: unknown,
  normalizeItem: (item: unknown) => unknown,
): unknown {
  const normalized = normalizeRtdbArray(value);
  return Array.isArray(normalized) ? normalized.map(normalizeItem) : normalized;
}

function normalizeTimeTrialEntry(value: unknown): unknown {
  if (!isRecord(value)) {
    return value;
  }
  return {
    ...value,
    uid: orNull(value.uid),
    bestLapMs: orNull(value.bestLapMs),
  };
}

function normalizePilotHeatResult(value: unknown): unknown {
  if (!isRecord(value)) {
    return value;
  }
  return {
    ...value,
    position: orNull(value.position),
    totalTimeMs: orNull(value.totalTimeMs),
  };
}

function normalizeFinalPilotStanding(value: unknown): unknown {
  if (!isRecord(value)) {
    return value;
  }
  return {
    ...value,
    uid: orNull(value.uid),
    heatResults: normalizeArrayItems(value.heatResults, normalizePilotHeatResult),
  };
}

function normalizeFinalBracketNode(value: unknown): unknown {
  if (!isRecord(value)) {
    return value;
  }
  return {
    ...value,
    standings: normalizeArrayItems(value.standings, normalizeFinalPilotStanding),
  };
}

function normalizeLiveBracketState(value: unknown): unknown {
  if (!isRecord(value)) {
    return value;
  }
  return {
    ...value,
    timeTrials: normalizeArrayItems(value.timeTrials, normalizeTimeTrialEntry),
    finals: normalizeArrayItems(value.finals, normalizeFinalBracketNode),
  };
}

function normalizeActivePilotProgress(value: unknown): unknown {
  if (!isRecord(value)) {
    return value;
  }
  return {
    ...value,
    uid: orNull(value.uid),
  };
}

function normalizeLiveActiveHeat(value: unknown): unknown {
  if (!isRecord(value)) {
    return value;
  }
  return {
    ...value,
    finalIndex: orNull(value.finalIndex),
    countdown: orNull(value.countdown),
    pilots: normalizeArrayItems(value.pilots, normalizeActivePilotProgress),
  };
}

function dispatchRootActiveHeat(
  data: Record<string, unknown>,
  callbacks: RaceFeedCallbacks,
  isPut: boolean,
): void {
  if (data.active_heat === null || (isPut && data.active_heat === undefined)) {
    callbacks.onActiveHeat(null);
    return;
  }
  const heat = parseLiveActiveHeat(normalizeLiveActiveHeat(data.active_heat));
  if (heat !== null) {
    callbacks.onActiveHeat(heat);
  }
}

function dispatchRootSnapshot(
  data: unknown,
  callbacks: RaceFeedCallbacks,
  isPut: boolean,
): void {
  if (!isRecord(data)) {
    return;
  }
  emitMetaIfValid(data.meta, callbacks);
  emitBracketIfValid(data.standings_and_bracket, callbacks);
  dispatchRootActiveHeat(data, callbacks, isPut);
}

function emitMetaIfValid(data: unknown, callbacks: RaceFeedCallbacks): void {
  const meta = parseLiveEventMeta(data);
  if (meta !== null) {
    callbacks.onMeta(meta);
  }
}

function emitBracketIfValid(data: unknown, callbacks: RaceFeedCallbacks): void {
  const bracket = parseLiveBracketState(normalizeLiveBracketState(data));
  if (bracket !== null) {
    callbacks.onBracket(bracket);
  }
}

function dispatchRtdbEvent(
  path: string,
  data: unknown,
  callbacks: RaceFeedCallbacks,
  isPut: boolean,
): void {
  if (path === '/') {
    dispatchRootSnapshot(data, callbacks, isPut);
    return;
  }
  if (path === '/meta') {
    emitMetaIfValid(data, callbacks);
    return;
  }
  if (path === '/standings_and_bracket') {
    emitBracketIfValid(data, callbacks);
    return;
  }
  dispatchActiveHeatPath(path, data, callbacks);
}

function dispatchActiveHeatPath(
  path: string,
  data: unknown,
  callbacks: RaceFeedCallbacks,
): void {
  if (path !== '/active_heat') {
    return;
  }
  if (data === null) {
    callbacks.onActiveHeat(null);
    return;
  }
  const heat = parseLiveActiveHeat(normalizeLiveActiveHeat(data));
  if (heat !== null) {
    callbacks.onActiveHeat(heat);
  }
}

/**
 * {@link RaceFeedAdapter} streaming `/live.json` from Firebase RTDB via native `EventSource` SSE.
 */
export class FirebaseRtdbAdapter implements RaceFeedAdapter {
  private readonly streamUrl: string;
  private readonly createEventSource: (url: string) => EventSourceLike;

  /**
   * Creates an RTDB Server-Sent Events adapter for `options.rtdbUrl`.
   */
  public constructor(options: FirebaseRtdbAdapterOptions) {
    this.streamUrl = normalizeLiveEndpoint(options.rtdbUrl);
    this.createEventSource = options.createEventSource ?? ((url) => new EventSource(url));
  }

  /**
   * Subscribes to RTDB `put` and `patch` SSE events on `/live.json`.
   */
  public subscribe(callbacks: RaceFeedCallbacks): () => void {
    const source = this.createEventSource(this.streamUrl);
    const handleStreamEvent = (isPut: boolean) => (event: Event): void => {
      const parsed = parseSseEvent(event);
      if (parsed !== null) {
        dispatchRtdbEvent(parsed.path, parsed.data, callbacks, isPut);
      }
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
