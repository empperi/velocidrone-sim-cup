import {
  parseLiveActiveHeat,
  parseLiveBracketState,
  parseLiveEventMeta,
} from './parsers';
import {
  applyRtdbTreeEvent,
  normalizeLiveActiveHeat,
  normalizeLiveBracketState,
} from './rtdbNormalize';
import {
  subscribeRtdbSseStream,
  type EventSourceLike,
  type RtdbSseTransportOptions,
} from './rtdbSseStream';
import { buildRtdbEndpointUrl } from './rtdbUrl';
import type { RaceFeedAdapter, RaceFeedCallbacks } from './types';

export type { EventSourceLike };

/**
 * Top-level `/live` subtrees dispatched by {@link FirebaseRtdbAdapter}.
 */
export type LiveSubtree = 'meta' | 'standings_and_bracket' | 'active_heat';

/**
 * Configuration options for {@link FirebaseRtdbAdapter}.
 */
export interface FirebaseRtdbAdapterOptions extends RtdbSseTransportOptions {
  readonly rtdbUrl: string;
}

const ALL_LIVE_SUBTREES: readonly LiveSubtree[] = [
  'meta',
  'standings_and_bracket',
  'active_heat',
];

function rootSegmentOf(path: string): string | null {
  const first = path.split('/').find((segment) => segment.length > 0);
  return first ?? null;
}

/**
 * Returns which top-level `/live` subtrees are affected by an RTDB SSE event path.
 */
export function affectedLiveSubtrees(path: string): readonly LiveSubtree[] {
  const root = rootSegmentOf(path);
  if (root === null) {
    return ALL_LIVE_SUBTREES;
  }
  if (root === 'meta' || root === 'standings_and_bracket' || root === 'active_heat') {
    return [root];
  }
  return [];
}

function dispatchMetaValue(data: unknown, callbacks: RaceFeedCallbacks): void {
  if (data === null || data === undefined) {
    callbacks.onMeta(null);
    return;
  }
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

function dispatchActiveHeatValue(data: unknown, callbacks: RaceFeedCallbacks): void {
  if (data === null || data === undefined) {
    callbacks.onActiveHeat(null);
    return;
  }
  const heat = parseLiveActiveHeat(normalizeLiveActiveHeat(data));
  if (heat !== null) {
    callbacks.onActiveHeat(heat);
  }
}

function emitSubtree(
  subtree: LiveSubtree,
  tree: Record<string, unknown>,
  callbacks: RaceFeedCallbacks,
): void {
  switch (subtree) {
    case 'meta':
      dispatchMetaValue(tree.meta, callbacks);
      return;
    case 'standings_and_bracket':
      emitBracketIfValid(tree.standings_and_bracket, callbacks);
      return;
    case 'active_heat':
      dispatchActiveHeatValue(tree.active_heat, callbacks);
      return;
  }
}

/**
 * {@link RaceFeedAdapter} streaming `/live.json` from Firebase RTDB via resilient SSE.
 */
export class FirebaseRtdbAdapter implements RaceFeedAdapter {
  private readonly streamUrl: string;
  private readonly transportOptions: RtdbSseTransportOptions;

  /**
   * Creates an RTDB Server-Sent Events adapter for `options.rtdbUrl`.
   */
  public constructor(options: FirebaseRtdbAdapterOptions) {
    this.streamUrl = buildRtdbEndpointUrl(options.rtdbUrl, '/live.json');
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
   * Subscribes to RTDB `put` and `patch` SSE events on `/live.json`, merging incremental updates
   * into an immutable local tree snapshot.
   */
  public subscribe(callbacks: RaceFeedCallbacks): () => void {
    let tree: Record<string, unknown> = {};
    return subscribeRtdbSseStream({
      ...this.transportOptions,
      url: this.streamUrl,
      onConnectionChange: (connected) => callbacks.onConnectionChange(connected),
      onData: (path, data, isPut) => {
        tree = applyRtdbTreeEvent(tree, path, data, isPut);
        for (const subtree of affectedLiveSubtrees(path)) {
          emitSubtree(subtree, tree, callbacks);
        }
      },
    });
  }
}
