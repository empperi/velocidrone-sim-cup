import { computed, onScopeDispose, shallowRef, type ComputedRef, type ShallowRef } from 'vue';
import { FirebaseRtdbAdapter } from '../adapters/firebaseRtdbAdapter';
import { LocalWebSocketAdapter } from '../adapters/localWsAdapter';
import type { RaceFeedAdapter, RaceFeedCallbacks } from '../adapters/types';
import type { LiveActiveHeat } from '../generated/LiveActiveHeat';
import type { LiveBracketState } from '../generated/LiveBracketState';
import type { LiveEventMeta } from '../generated/LiveEventMeta';

/**
 * High-level UI connection phase derived from transport state and event `active` flag.
 */
export type LiveConnectionStatus = 'connecting' | 'live' | 'offline';

/**
 * Reactive state exposed by {@link useLiveRaceFeed}.
 */
export interface LiveRaceFeedState {
  readonly status: ComputedRef<LiveConnectionStatus>;
  readonly connected: ShallowRef<boolean>;
  readonly meta: ShallowRef<LiveEventMeta | null>;
  readonly bracket: ShallowRef<LiveBracketState | null>;
  readonly activeHeat: ShallowRef<LiveActiveHeat | null>;
}

interface FeedWatermarks {
  readonly meta: number | null;
  readonly bracket: number | null;
  readonly activeHeat: number | null;
}

function emptyWatermarks(): FeedWatermarks {
  return { meta: null, bracket: null, activeHeat: null };
}

function nonEmpty(value: string | null | undefined): string | null {
  if (value === null || value === undefined || value.length === 0) {
    return null;
  }
  return value;
}

/**
 * Selects the appropriate {@link RaceFeedAdapter} from URL query parameters and environment config.
 */
export function selectLiveAdapter(
  search: string,
  host: string,
  envRtdbUrl?: string,
): RaceFeedAdapter {
  const params = new URLSearchParams(search);
  const wsUrl = nonEmpty(params.get('ws'));
  if (wsUrl !== null) {
    return new LocalWebSocketAdapter({ url: wsUrl });
  }
  if (params.get('source') === 'local') {
    return new LocalWebSocketAdapter({ url: `ws://${host}:9000/ws` });
  }
  const rtdbUrl = nonEmpty(params.get('rtdb')) ?? nonEmpty(envRtdbUrl);
  if (rtdbUrl !== null) {
    return new FirebaseRtdbAdapter({ rtdbUrl });
  }
  return new LocalWebSocketAdapter({ url: `ws://${host}:9000/ws` });
}

function isBeforeWatermark(watermark: number | null, nextUpdatedAt: number): boolean {
  return watermark !== null && nextUpdatedAt < watermark;
}

function isNewSessionMeta(prev: LiveEventMeta | null, next: LiveEventMeta): boolean {
  if (prev === null) {
    return false;
  }
  return next.eventId !== prev.eventId || (prev.phase !== 'lobbySetup' && next.phase === 'lobbySetup');
}

function deriveLiveStatus(
  connected: boolean,
  hasConnectedOnce: boolean,
  meta: LiveEventMeta | null,
): LiveConnectionStatus {
  if (!connected) {
    return hasConnectedOnce ? 'offline' : 'connecting';
  }
  if (meta !== null && !meta.active) {
    return 'offline';
  }
  return 'live';
}

function nextMetaWatermarks(
  watermarks: FeedWatermarks,
  nextMeta: LiveEventMeta,
  resetSession: boolean,
): FeedWatermarks {
  return {
    meta: nextMeta.updatedAt,
    bracket: resetSession ? null : watermarks.bracket,
    activeHeat: resetSession ? null : watermarks.activeHeat,
  };
}

interface FeedStore {
  readonly connected: ShallowRef<boolean>;
  readonly hasConnectedOnce: ShallowRef<boolean>;
  readonly meta: ShallowRef<LiveEventMeta | null>;
  readonly bracket: ShallowRef<LiveBracketState | null>;
  readonly activeHeat: ShallowRef<LiveActiveHeat | null>;
  readonly callbacks: RaceFeedCallbacks;
}

function createFeedState(): FeedStore {
  const hasConnectedOnce = shallowRef(false);
  const connected = shallowRef(false);
  const meta = shallowRef<LiveEventMeta | null>(null);
  const bracket = shallowRef<LiveBracketState | null>(null);
  const activeHeat = shallowRef<LiveActiveHeat | null>(null);
  let watermarks = emptyWatermarks();
  const callbacks: RaceFeedCallbacks = {
    onMeta(nextMeta: LiveEventMeta): void {
      if (isBeforeWatermark(watermarks.meta, nextMeta.updatedAt)) {
        return;
      }
      const resetSession = isNewSessionMeta(meta.value, nextMeta);
      if (resetSession) {
        activeHeat.value = null;
      }
      watermarks = nextMetaWatermarks(watermarks, nextMeta, resetSession);
      meta.value = nextMeta;
    },
    onBracket(nextBracket: LiveBracketState): void {
      if (isBeforeWatermark(watermarks.bracket, nextBracket.updatedAt)) {
        return;
      }
      watermarks = { ...watermarks, bracket: nextBracket.updatedAt };
      bracket.value = nextBracket;
    },
    onActiveHeat(nextHeat: LiveActiveHeat | null): void {
      if (nextHeat !== null && isBeforeWatermark(watermarks.activeHeat, nextHeat.updatedAt)) {
        return;
      }
      watermarks = { ...watermarks, activeHeat: nextHeat === null ? null : nextHeat.updatedAt };
      activeHeat.value = nextHeat;
    },
    onConnectionChange(isConnected: boolean): void {
      connected.value = isConnected;
      if (isConnected) {
        hasConnectedOnce.value = true;
        watermarks = emptyWatermarks();
      }
    },
  };
  return { connected, hasConnectedOnce, meta, bracket, activeHeat, callbacks };
}

/**
 * Thin Vue composable binding a {@link RaceFeedAdapter} into `shallowRef` snapshots.
 */
export function useLiveRaceFeed(adapter: RaceFeedAdapter): LiveRaceFeedState {
  const { connected, hasConnectedOnce, meta, bracket, activeHeat, callbacks } = createFeedState();
  const status = computed<LiveConnectionStatus>(() =>
    deriveLiveStatus(connected.value, hasConnectedOnce.value, meta.value),
  );
  const unsubscribe = adapter.subscribe(callbacks);

  onScopeDispose(() => {
    unsubscribe();
  });

  return { status, connected, meta, bracket, activeHeat };
}
