import {
  isRecord,
  parseLiveActiveHeat,
  parseLiveBracketState,
  parseLiveEventMeta,
} from './parsers';
import {
  normalizeLiveActiveHeat,
  normalizeLiveBracketState,
  parseRtdbSseEvent,
} from './rtdbNormalize';
import { buildRtdbEndpointUrl } from './rtdbUrl';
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

function dispatchRootMeta(
  data: Record<string, unknown>,
  callbacks: RaceFeedCallbacks,
  isPut: boolean,
): void {
  if (data.meta === null || (isPut && data.meta === undefined)) {
    callbacks.onMeta(null);
    return;
  }
  emitMetaIfValid(data.meta, callbacks);
}

function dispatchRootSnapshot(
  data: unknown,
  callbacks: RaceFeedCallbacks,
  isPut: boolean,
): void {
  if (data === null) {
    callbacks.onMeta(null);
    callbacks.onActiveHeat(null);
    return;
  }
  if (!isRecord(data)) {
    return;
  }
  dispatchRootMeta(data, callbacks, isPut);
  emitBracketIfValid(data.standings_and_bracket, callbacks);
  dispatchRootActiveHeat(data, callbacks, isPut);
}

function dispatchMetaPath(data: unknown, callbacks: RaceFeedCallbacks): void {
  if (data === null) {
    callbacks.onMeta(null);
    return;
  }
  emitMetaIfValid(data, callbacks);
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
    dispatchMetaPath(data, callbacks);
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
    this.streamUrl = buildRtdbEndpointUrl(options.rtdbUrl, '/live.json');
    this.createEventSource = options.createEventSource ?? ((url) => new EventSource(url));
  }

  /**
   * Subscribes to RTDB `put` and `patch` SSE events on `/live.json`.
   */
  public subscribe(callbacks: RaceFeedCallbacks): () => void {
    const source = this.createEventSource(this.streamUrl);
    const handleStreamEvent = (isPut: boolean) => (event: Event): void => {
      const parsed = parseRtdbSseEvent(event);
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
