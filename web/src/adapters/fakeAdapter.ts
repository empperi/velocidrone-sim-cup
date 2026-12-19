import type { LiveActiveHeat } from '../generated/LiveActiveHeat';
import type { LiveBracketState } from '../generated/LiveBracketState';
import type { LiveEventMeta } from '../generated/LiveEventMeta';
import type { RaceFeedAdapter, RaceFeedCallbacks } from './types';

/**
 * Deterministic in-memory {@link RaceFeedAdapter} for Vitest component and composable tests.
 */
export class FakeRaceFeedAdapter implements RaceFeedAdapter {
  private readonly subscribers = new Set<RaceFeedCallbacks>();

  /**
   * Registers `callbacks` and returns an idempotent unsubscribe function.
   */
  public subscribe(callbacks: RaceFeedCallbacks): () => void {
    this.subscribers.add(callbacks);
    return (): void => {
      this.subscribers.delete(callbacks);
    };
  }

  /**
   * Broadcasts an event metadata update (or `null`) to all active subscribers.
   */
  public emitMeta(meta: LiveEventMeta | null): void {
    this.subscribers.forEach((cb) => cb.onMeta(meta));
  }

  /**
   * Broadcasts a Time Trial and Finals bracket snapshot to all active subscribers.
   */
  public emitBracket(bracket: LiveBracketState): void {
    this.subscribers.forEach((cb) => cb.onBracket(bracket));
  }

  /**
   * Broadcasts an active heat telemetry update (or `null`) to all active subscribers.
   */
  public emitActiveHeat(heat: LiveActiveHeat | null): void {
    this.subscribers.forEach((cb) => cb.onActiveHeat(heat));
  }

  /**
   * Broadcasts a connection status transition to all active subscribers.
   */
  public emitConnectionChange(connected: boolean): void {
    this.subscribers.forEach((cb) => cb.onConnectionChange(connected));
  }

  /**
   * Returns the number of currently subscribed listeners.
   */
  public activeSubscriberCount(): number {
    return this.subscribers.size;
  }
}
