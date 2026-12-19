import type { LiveActiveHeat } from '../generated/LiveActiveHeat';
import type { LiveBracketState } from '../generated/LiveBracketState';
import type { LiveEventMeta } from '../generated/LiveEventMeta';

/**
 * Callback hooks invoked by a {@link RaceFeedAdapter} as live updates arrive.
 */
export interface RaceFeedCallbacks {
  /**
   * Invoked when event metadata changes or clears (`/live/meta`).
   */
  readonly onMeta: (meta: LiveEventMeta | null) => void;
  /**
   * Invoked when Time Trial or Finals bracket state updates (`/live/standings_and_bracket`).
   */
  readonly onBracket: (bracket: LiveBracketState) => void;
  /**
   * Invoked when the active heat telemetry updates or clears (`/live/active_heat`).
   */
  readonly onActiveHeat: (heat: LiveActiveHeat | null) => void;
  /**
   * Invoked when the underlying transport connects or disconnects.
   */
  readonly onConnectionChange: (connected: boolean) => void;
}

/**
 * Transport abstraction for live race telemetry (WebSocket, Firebase RTDB SSE, or test fake).
 */
export interface RaceFeedAdapter {
  /**
   * Starts streaming updates to `callbacks` and returns an idempotent unsubscribe function.
   */
  subscribe(callbacks: RaceFeedCallbacks): () => void;
}

/**
 * Discriminated union of parsed live feed messages emitted by the local WebSocket server.
 */
export type LiveFeedMessage =
  | { readonly kind: 'meta'; readonly payload: LiveEventMeta }
  | { readonly kind: 'bracket'; readonly payload: LiveBracketState }
  | { readonly kind: 'activeHeat'; readonly payload: LiveActiveHeat | null };
