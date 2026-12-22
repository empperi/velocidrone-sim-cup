import { computed, onScopeDispose, shallowRef, type ComputedRef, type ShallowRef } from 'vue';
import { FirebaseRtdbAdapter } from '../adapters/firebaseRtdbAdapter';
import { LocalWebSocketAdapter } from '../adapters/localWsAdapter';
import type { RaceFeedAdapter, RaceFeedCallbacks } from '../adapters/types';
import { SystemClock, type Clock, type UnixMicros } from '../clock';
import type { LiveActiveHeat } from '../generated/LiveActiveHeat';
import type { LiveBracketState } from '../generated/LiveBracketState';
import type { LiveEventMeta } from '../generated/LiveEventMeta';

/**
 * Default timeout after which an active `/live/meta` snapshot is treated as stale.
 */
export const DEFAULT_LIVE_STALE_TIMEOUT_MS = 180_000;

/**
 * Default interval for re-evaluating `/live/meta` staleness against the clock.
 */
export const DEFAULT_STALE_CHECK_INTERVAL_MS = 15_000;

/**
 * Default grace period during which a transient disconnect stays `'reconnecting'`
 * instead of flipping an active race view to `'offline'`.
 */
export const DEFAULT_RECONNECT_GRACE_MS = 15_000;

/**
 * Optional clock, staleness, and reconnect-grace thresholds for {@link useLiveRaceFeed}.
 */
export interface UseLiveRaceFeedOptions {
  readonly clock?: Clock | undefined;
  readonly staleAfterMs?: number | undefined;
  readonly checkIntervalMs?: number | undefined;
  readonly reconnectGraceMs?: number | undefined;
}

/**
 * High-level UI connection phase derived from transport state and event `active` flag.
 */
export type LiveConnectionStatus = 'connecting' | 'live' | 'reconnecting' | 'offline';

/**
 * Reactive state exposed by {@link useLiveRaceFeed}.
 */
export interface LiveRaceFeedState {
  readonly status: ComputedRef<LiveConnectionStatus>;
  readonly isStale: ComputedRef<boolean>;
  readonly connected: ShallowRef<boolean>;
  readonly meta: ShallowRef<LiveEventMeta | null>;
  readonly bracket: ShallowRef<LiveBracketState | null>;
  readonly activeHeat: ShallowRef<LiveActiveHeat | null>;
}

/**
 * Returns `true` when an active live metadata snapshot has exceeded `staleAfterMs`.
 */
export function isMetaStale(
  meta: LiveEventMeta | null,
  now: UnixMicros,
  staleAfterMs: number = DEFAULT_LIVE_STALE_TIMEOUT_MS,
): boolean {
  return (
    meta !== null &&
    meta.active &&
    Number.isFinite(staleAfterMs) &&
    now - meta.updatedAt > staleAfterMs * 1000
  );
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

interface LiveStatusInput {
  readonly connected: boolean;
  readonly hasConnectedOnce: boolean;
  readonly meta: LiveEventMeta | null;
  readonly receivedEmptyMeta: boolean;
  readonly isStale: boolean;
  readonly disconnectedAt: UnixMicros | null;
  readonly now: UnixMicros;
  readonly reconnectGraceMs: number;
}

function isWithinReconnectGrace(
  meta: LiveEventMeta | null,
  disconnectedAt: UnixMicros | null,
  now: UnixMicros,
  reconnectGraceMs: number,
): boolean {
  if (meta === null || !meta.active || disconnectedAt === null) {
    return false;
  }
  if (!Number.isFinite(reconnectGraceMs)) {
    return true;
  }
  return reconnectGraceMs > 0 && now - disconnectedAt <= reconnectGraceMs * 1000;
}

function deriveDisconnectedStatus(input: LiveStatusInput): LiveConnectionStatus {
  if (!input.hasConnectedOnce) {
    return 'connecting';
  }
  if (input.receivedEmptyMeta || input.isStale) {
    return 'offline';
  }
  return isWithinReconnectGrace(
    input.meta,
    input.disconnectedAt,
    input.now,
    input.reconnectGraceMs,
  )
    ? 'reconnecting'
    : 'offline';
}

function deriveLiveStatus(input: LiveStatusInput): LiveConnectionStatus {
  if (!input.connected) {
    return deriveDisconnectedStatus(input);
  }
  if (input.receivedEmptyMeta || input.isStale) {
    return 'offline';
  }
  if (input.meta !== null && !input.meta.active) {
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
  readonly disconnectedAt: ShallowRef<UnixMicros | null>;
  readonly meta: ShallowRef<LiveEventMeta | null>;
  readonly bracket: ShallowRef<LiveBracketState | null>;
  readonly activeHeat: ShallowRef<LiveActiveHeat | null>;
  readonly callbacks: RaceFeedCallbacks;
  readonly stopGraceTimer: () => void;
}

interface DisconnectTracker {
  readonly disconnectedAt: ShallowRef<UnixMicros | null>;
  readonly markConnected: () => void;
  readonly markDisconnected: (hasConnectedOnce: boolean) => void;
  readonly stop: () => void;
}

function createDisconnectTracker(
  clock: Clock,
  reconnectGraceMs: number,
  onGraceCheck: () => void,
): DisconnectTracker {
  const disconnectedAt = shallowRef<UnixMicros | null>(null);
  let graceTimer: ReturnType<typeof setTimeout> | null = null;
  const clearGraceTimer = (): void => {
    if (graceTimer !== null) {
      clearTimeout(graceTimer);
      graceTimer = null;
    }
  };
  const markConnected = (): void => {
    clearGraceTimer();
    disconnectedAt.value = null;
  };
  const markDisconnected = (hasConnectedOnce: boolean): void => {
    if (!hasConnectedOnce || disconnectedAt.value !== null) {
      return;
    }
    disconnectedAt.value = clock.now();
    if (!Number.isFinite(reconnectGraceMs) || reconnectGraceMs <= 0) {
      return;
    }
    graceTimer = setTimeout(() => {
      graceTimer = null;
      onGraceCheck();
    }, reconnectGraceMs + 1);
  };
  return { disconnectedAt, markConnected, markDisconnected, stop: clearGraceTimer };
}

function createFeedCallbacks(
  commit: (next: FeedSnapshot) => void,
  readSnapshot: () => FeedSnapshot,
  onConnection: (isConnected: boolean) => void,
  onClockSample: () => void,
): RaceFeedCallbacks {
  return {
    onMeta: (nextMeta) => {
      onClockSample();
      commit(transitionMeta(readSnapshot(), nextMeta));
    },
    onBracket: (nextBracket) => commit(transitionBracket(readSnapshot(), nextBracket)),
    onActiveHeat: (nextHeat) => commit(transitionActiveHeat(readSnapshot(), nextHeat)),
    onConnectionChange: onConnection,
  };
}

function createFeedState(
  clock: Clock,
  reconnectGraceMs: number,
  onClockSample: () => void,
): FeedStore {
  const hasConnectedOnce = shallowRef(false);
  const connected = shallowRef(false);
  const receivedEmptyMeta = shallowRef(false);
  const meta = shallowRef<LiveEventMeta | null>(null);
  const bracket = shallowRef<LiveBracketState | null>(null);
  const activeHeat = shallowRef<LiveActiveHeat | null>(null);
  const tracker = createDisconnectTracker(clock, reconnectGraceMs, onClockSample);
  let snapshot = emptyFeedSnapshot();
  const commit = (next: FeedSnapshot): void => {
    snapshot = next;
    meta.value = next.meta;
    bracket.value = next.bracket;
    activeHeat.value = next.activeHeat;
    receivedEmptyMeta.value = next.receivedEmptyMeta;
  };
  const onConnection = (isConnected: boolean): void => {
    connected.value = isConnected;
    if (isConnected) {
      tracker.markConnected();
      hasConnectedOnce.value = true;
      onClockSample();
      commit({ ...snapshot, receivedEmptyMeta: false, watermarks: emptyWatermarks() });
      return;
    }
    tracker.markDisconnected(hasConnectedOnce.value);
    onClockSample();
  };
  const callbacks = createFeedCallbacks(commit, () => snapshot, onConnection, onClockSample);
  return {
    connected,
    hasConnectedOnce,
    receivedEmptyMeta,
    disconnectedAt: tracker.disconnectedAt,
    meta,
    bracket,
    activeHeat,
    callbacks,
    stopGraceTimer: tracker.stop,
  };
}

interface ResolvedFeedOptions {
  readonly clock: Clock;
  readonly staleAfterMs: number;
  readonly checkIntervalMs: number;
  readonly reconnectGraceMs: number;
}

function resolveFeedOptions(options: UseLiveRaceFeedOptions = {}): ResolvedFeedOptions {
  return {
    clock: options.clock ?? new SystemClock(),
    staleAfterMs: options.staleAfterMs ?? DEFAULT_LIVE_STALE_TIMEOUT_MS,
    checkIntervalMs: options.checkIntervalMs ?? DEFAULT_STALE_CHECK_INTERVAL_MS,
    reconnectGraceMs: options.reconnectGraceMs ?? DEFAULT_RECONNECT_GRACE_MS,
  };
}

function startStaleCheckTimer(
  staleAfterMs: number,
  checkIntervalMs: number,
  onTick: () => void,
): () => void {
  if (!Number.isFinite(staleAfterMs) || checkIntervalMs <= 0) {
    return () => undefined;
  }
  const timer = setInterval(onTick, checkIntervalMs);
  return () => clearInterval(timer);
}

/**
 * Thin Vue composable binding a {@link RaceFeedAdapter} into `shallowRef` snapshots.
 */
export function useLiveRaceFeed(
  adapter: RaceFeedAdapter,
  options?: UseLiveRaceFeedOptions,
): LiveRaceFeedState {
  const { clock, staleAfterMs, checkIntervalMs, reconnectGraceMs } = resolveFeedOptions(options);
  const nowMicros = shallowRef<UnixMicros>(clock.now());
  const sampleNow = (): void => {
    nowMicros.value = clock.now();
  };
  const store = createFeedState(clock, reconnectGraceMs, sampleNow);
  const isStale = computed<boolean>(() => isMetaStale(store.meta.value, nowMicros.value, staleAfterMs));
  const status = computed<LiveConnectionStatus>(() =>
    deriveLiveStatus({
      connected: store.connected.value,
      hasConnectedOnce: store.hasConnectedOnce.value,
      meta: store.meta.value,
      receivedEmptyMeta: store.receivedEmptyMeta.value,
      isStale: isStale.value,
      disconnectedAt: store.disconnectedAt.value,
      now: nowMicros.value,
      reconnectGraceMs,
    }),
  );
  const unsubscribe = adapter.subscribe(store.callbacks);
  const stopTimer = startStaleCheckTimer(staleAfterMs, checkIntervalMs, sampleNow);

  onScopeDispose(() => {
    stopTimer();
    store.stopGraceTimer();
    unsubscribe();
  });

  return {
    status,
    isStale,
    connected: store.connected,
    meta: store.meta,
    bracket: store.bracket,
    activeHeat: store.activeHeat,
  };
}
