import { computed, onScopeDispose, shallowRef, type ComputedRef, type ShallowRef } from 'vue';
import { FirebaseRtdbAdapter } from '../adapters/firebaseRtdbAdapter';
import { LocalWebSocketAdapter } from '../adapters/localWsAdapter';
import type { RaceFeedAdapter } from '../adapters/types';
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

/**
 * Thin Vue composable binding a {@link RaceFeedAdapter} into `shallowRef` snapshots.
 */
export function useLiveRaceFeed(adapter: RaceFeedAdapter): LiveRaceFeedState {
  const hasConnectedOnce = shallowRef(false);
  const connected = shallowRef(false);
  const meta = shallowRef<LiveEventMeta | null>(null);
  const bracket = shallowRef<LiveBracketState | null>(null);
  const activeHeat = shallowRef<LiveActiveHeat | null>(null);

  const status = computed<LiveConnectionStatus>(() => {
    if (!connected.value) {
      return hasConnectedOnce.value ? 'offline' : 'connecting';
    }
    if (meta.value !== null && !meta.value.active) {
      return 'offline';
    }
    return 'live';
  });

  const unsubscribe = adapter.subscribe({
    onMeta(nextMeta: LiveEventMeta): void {
      meta.value = nextMeta;
    },
    onBracket(nextBracket: LiveBracketState): void {
      bracket.value = nextBracket;
    },
    onActiveHeat(nextHeat: LiveActiveHeat | null): void {
      activeHeat.value = nextHeat;
    },
    onConnectionChange(isConnected: boolean): void {
      connected.value = isConnected;
      if (isConnected) {
        hasConnectedOnce.value = true;
      }
    },
  });

  onScopeDispose(() => {
    unsubscribe();
  });

  return {
    status,
    connected,
    meta,
    bracket,
    activeHeat,
  };
}
