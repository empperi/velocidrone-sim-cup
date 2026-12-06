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

function dispatchRootSnapshot(data: unknown, callbacks: RaceFeedCallbacks): void {
  if (!isRecord(data)) {
    return;
  }
  const meta = parseLiveEventMeta(data.meta);
  if (meta !== null) {
    callbacks.onMeta(meta);
  }
  const bracket = parseLiveBracketState(data.standings_and_bracket);
  if (bracket !== null) {
    callbacks.onBracket(bracket);
  }
  if (data.active_heat === null) {
    callbacks.onActiveHeat(null);
    return;
  }
  const heat = parseLiveActiveHeat(data.active_heat);
  if (heat !== null) {
    callbacks.onActiveHeat(heat);
  }
}

function emitMetaIfValid(data: unknown, callbacks: RaceFeedCallbacks): void {
  const meta = parseLiveEventMeta(data);
  if (meta !== null) {
    callbacks.onMeta(meta);
  }
}

function emitBracketIfValid(data: unknown, callbacks: RaceFeedCallbacks): void {
  const bracket = parseLiveBracketState(data);
  if (bracket !== null) {
    callbacks.onBracket(bracket);
  }
}

function dispatchRtdbEvent(
  path: string,
  data: unknown,
  callbacks: RaceFeedCallbacks,
): void {
  if (path === '/') {
    dispatchRootSnapshot(data, callbacks);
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
  const heat = parseLiveActiveHeat(data);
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
    const onStreamEvent = (event: Event): void => {
      const parsed = parseSseEvent(event);
      if (parsed !== null) {
        dispatchRtdbEvent(parsed.path, parsed.data, callbacks);
      }
    };

    source.addEventListener('open', () => {
      callbacks.onConnectionChange(true);
    });
    source.addEventListener('error', () => {
      callbacks.onConnectionChange(false);
    });
    source.addEventListener('put', onStreamEvent);
    source.addEventListener('patch', onStreamEvent);

    return (): void => {
      source.close();
    };
  }
}
