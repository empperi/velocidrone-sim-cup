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
  receivedEmptyMeta: boolean,
): LiveConnectionStatus {
  if (!connected) {
    return hasConnectedOnce ? 'offline' : 'connecting';
  }
  if (receivedEmptyMeta) {
    return 'offline';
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

interface FeedSnapshot {
  readonly meta: LiveEventMeta | null;
  readonly bracket: LiveBracketState | null;
  readonly activeHeat: LiveActiveHeat | null;
  readonly receivedEmptyMeta: boolean;
  readonly watermarks: FeedWatermarks;
}

function emptyFeedSnapshot(): FeedSnapshot {
  return {
    meta: null,
    bracket: null,
    activeHeat: null,
    receivedEmptyMeta: false,
    watermarks: emptyWatermarks(),
  };
}

function transitionMeta(snapshot: FeedSnapshot, nextMeta: LiveEventMeta | null): FeedSnapshot {
  if (nextMeta === null) {
    return { ...emptyFeedSnapshot(), receivedEmptyMeta: true };
  }
  if (isBeforeWatermark(snapshot.watermarks.meta, nextMeta.updatedAt)) {
    return snapshot;
  }
  const resetSession = isNewSessionMeta(snapshot.meta, nextMeta);
  return {
    meta: nextMeta,
    bracket: snapshot.bracket,
    activeHeat: resetSession ? null : snapshot.activeHeat,
    receivedEmptyMeta: false,
    watermarks: nextMetaWatermarks(snapshot.watermarks, nextMeta, resetSession),
  };
}

function transitionBracket(snapshot: FeedSnapshot, nextBracket: LiveBracketState): FeedSnapshot {
  if (isBeforeWatermark(snapshot.watermarks.bracket, nextBracket.updatedAt)) {
    return snapshot;
  }
  return {
    ...snapshot,
    bracket: nextBracket,
    watermarks: { ...snapshot.watermarks, bracket: nextBracket.updatedAt },
  };
}

function transitionActiveHeat(
  snapshot: FeedSnapshot,
  nextHeat: LiveActiveHeat | null,
): FeedSnapshot {
  if (nextHeat !== null && isBeforeWatermark(snapshot.watermarks.activeHeat, nextHeat.updatedAt)) {
    return snapshot;
  }
  return {
    ...snapshot,
    activeHeat: nextHeat,
    watermarks: { ...snapshot.watermarks, activeHeat: nextHeat === null ? null : nextHeat.updatedAt },
  };
}

interface FeedStore {
  readonly connected: ShallowRef<boolean>;
  readonly hasConnectedOnce: ShallowRef<boolean>;
  readonly receivedEmptyMeta: ShallowRef<boolean>;
  readonly meta: ShallowRef<LiveEventMeta | null>;
  readonly bracket: ShallowRef<LiveBracketState | null>;
  readonly activeHeat: ShallowRef<LiveActiveHeat | null>;
  readonly callbacks: RaceFeedCallbacks;
}

function createFeedState(): FeedStore {
  const hasConnectedOnce = shallowRef(false);
  const connected = shallowRef(false);
  const receivedEmptyMeta = shallowRef(false);
  const meta = shallowRef<LiveEventMeta | null>(null);
  const bracket = shallowRef<LiveBracketState | null>(null);
  const activeHeat = shallowRef<LiveActiveHeat | null>(null);
  let snapshot = emptyFeedSnapshot();
  const commit = (next: FeedSnapshot): void => {
    snapshot = next;
    meta.value = next.meta;
    bracket.value = next.bracket;
    activeHeat.value = next.activeHeat;
    receivedEmptyMeta.value = next.receivedEmptyMeta;
  };
  const callbacks: RaceFeedCallbacks = {
    onMeta: (nextMeta) => commit(transitionMeta(snapshot, nextMeta)),
    onBracket: (nextBracket) => commit(transitionBracket(snapshot, nextBracket)),
    onActiveHeat: (nextHeat) => commit(transitionActiveHeat(snapshot, nextHeat)),
    onConnectionChange(isConnected: boolean): void {
      connected.value = isConnected;
      if (isConnected) {
        hasConnectedOnce.value = true;
        commit({ ...snapshot, receivedEmptyMeta: false, watermarks: emptyWatermarks() });
      }
    },
  };
  return { connected, hasConnectedOnce, receivedEmptyMeta, meta, bracket, activeHeat, callbacks };
}

/**
 * Thin Vue composable binding a {@link RaceFeedAdapter} into `shallowRef` snapshots.
 */
export function useLiveRaceFeed(adapter: RaceFeedAdapter): LiveRaceFeedState {
  const { connected, hasConnectedOnce, receivedEmptyMeta, meta, bracket, activeHeat, callbacks } =
    createFeedState();
  const status = computed<LiveConnectionStatus>(() =>
    deriveLiveStatus(connected.value, hasConnectedOnce.value, meta.value, receivedEmptyMeta.value),
  );
  const unsubscribe = adapter.subscribe(callbacks);

  onScopeDispose(() => {
    unsubscribe();
  });

  return { status, connected, meta, bracket, activeHeat };
}
