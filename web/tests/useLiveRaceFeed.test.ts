import { effectScope } from 'vue';
import { describe, expect, it, vi } from 'vitest';
import { FakeRaceFeedAdapter } from '../src/adapters/fakeAdapter';
import { FakeClock, unixMicros } from '../src/clock';
import {
  DEFAULT_LIVE_STALE_TIMEOUT_MS,
  DEFAULT_RECONNECT_GRACE_MS,
  DEFAULT_STALE_CHECK_INTERVAL_MS,
  isMetaStale,
  useLiveRaceFeed,
  type LiveRaceFeedState,
  type UseLiveRaceFeedOptions,
} from '../src/composables/useLiveRaceFeed';

function mountFeed(
  adapter: FakeRaceFeedAdapter,
  options?: UseLiveRaceFeedOptions,
): { readonly feed: LiveRaceFeedState; readonly stop: () => void } {
  const scope = effectScope();
  const feed = scope.run(() => useLiveRaceFeed(adapter, options));
  if (feed === undefined) {
    throw new Error('useLiveRaceFeed scope returned undefined');
  }
  return { feed, stop: () => scope.stop() };
}
import type { LiveActiveHeat } from '../src/generated/LiveActiveHeat';
import type { LiveBracketState } from '../src/generated/LiveBracketState';
import type { LiveEventMeta } from '../src/generated/LiveEventMeta';

function makeMeta(updatedAt: number, title: string): LiveEventMeta {
  return {
    eventId: '01-live',
    title,
    trackName: 'Arena',
    phase: 'finalsRunning',
    active: true,
    updatedAt: unixMicros(updatedAt),
  };
}

function makeBracket(updatedAt: number, pilotName: string): LiveBracketState {
  return {
    timeTrials: [
      {
        rank: 1,
        pilotName,
        uid: 1001,
        metric: { kind: 'singleLap', bestLapMs: 18_500 },
        bestLapMs: 18_500,
        runsCount: 2,
        achievedAt: 1_000_000,
      },
    ],
    finals: [],
    updatedAt: unixMicros(updatedAt),
  };
}

function makeActiveHeat(updatedAt: number, heatNumber: number): LiveActiveHeat {
  return {
    finalIndex: 0,
    heatNumber,
    phase: 'finalsRunning',
    countdown: null,
    raceActive: true,
    pilots: [],
    updatedAt: unixMicros(updatedAt),
  };
}

describe('useLiveRaceFeed', () => {
  it('ignores stale meta and bracket updates while applying newer updates', () => {
    const adapter = new FakeRaceFeedAdapter();
    const clock = new FakeClock(unixMicros(10_000));
    const scope = effectScope();
    const feed = scope.run(() => useLiveRaceFeed(adapter, { clock }));
    if (feed === undefined) {
      throw new Error('useLiveRaceFeed scope returned undefined');
    }

    adapter.emitConnectionChange(true);
    adapter.emitMeta(makeMeta(2_000, 'Newer Title'));
    adapter.emitMeta(makeMeta(1_000, 'Stale Title'));
    expect(feed.meta.value?.title).toBe('Newer Title');

    adapter.emitMeta(makeMeta(3_000, 'Latest Title'));
    expect(feed.meta.value?.title).toBe('Latest Title');

    adapter.emitBracket(makeBracket(2_000, 'NewerPilot'));
    adapter.emitBracket(makeBracket(1_500, 'StalePilot'));
    expect(feed.bracket.value?.timeTrials[0]?.pilotName).toBe('NewerPilot');

    adapter.emitBracket(makeBracket(2_500, 'LatestPilot'));
    expect(feed.bracket.value?.timeTrials[0]?.pilotName).toBe('LatestPilot');

    scope.stop();
  });

  it('ignores stale activeHeat updates while allowing null clears and subsequent heats', () => {
    const adapter = new FakeRaceFeedAdapter();
    const clock = new FakeClock(unixMicros(10_000));
    const scope = effectScope();
    const feed = scope.run(() => useLiveRaceFeed(adapter, { clock }));
    if (feed === undefined) {
      throw new Error('useLiveRaceFeed scope returned undefined');
    }

    adapter.emitActiveHeat(makeActiveHeat(2_000, 2));
    adapter.emitActiveHeat(makeActiveHeat(1_000, 1));
    expect(feed.activeHeat.value?.heatNumber).toBe(2);

    adapter.emitActiveHeat(null);
    expect(feed.activeHeat.value).toBeNull();

    adapter.emitActiveHeat(makeActiveHeat(1_500, 3));
    expect(feed.activeHeat.value?.heatNumber).toBe(3);

    scope.stop();
  });

  it('resets monotonicity watermarks on reconnect so restarted replays update immediately', () => {
    const adapter = new FakeRaceFeedAdapter();
    const clock = new FakeClock(unixMicros(10_000));
    const scope = effectScope();
    const feed = scope.run(() => useLiveRaceFeed(adapter, { clock }));
    if (feed === undefined) {
      throw new Error('useLiveRaceFeed scope returned undefined');
    }

    adapter.emitConnectionChange(true);
    adapter.emitMeta(makeMeta(5_000, 'Run 1 Event'));
    adapter.emitBracket(makeBracket(5_000, 'Run1Pilot'));
    adapter.emitActiveHeat(makeActiveHeat(5_000, 4));

    adapter.emitConnectionChange(false);
    expect(feed.status.value).toBe('reconnecting');

    adapter.emitConnectionChange(true);
    adapter.emitMeta(makeMeta(1_000, 'Run 2 Event'));
    adapter.emitBracket(makeBracket(1_000, 'Run2Pilot'));
    adapter.emitActiveHeat(makeActiveHeat(1_000, 1));

    expect(feed.status.value).toBe('live');
    expect(feed.meta.value?.title).toBe('Run 2 Event');
    expect(feed.bracket.value?.timeTrials[0]?.pilotName).toBe('Run2Pilot');
    expect(feed.activeHeat.value?.heatNumber).toBe(1);

    adapter.emitMeta(makeMeta(900, 'Stale Run 2'));
    expect(feed.meta.value?.title).toBe('Run 2 Event');

    scope.stop();
  });

  it('transitions to offline, clears state, and resets watermarks on null meta', () => {
    const adapter = new FakeRaceFeedAdapter();
    const clock = new FakeClock(unixMicros(10_000));
    const scope = effectScope();
    const feed = scope.run(() => useLiveRaceFeed(adapter, { clock }));
    if (feed === undefined) {
      throw new Error('useLiveRaceFeed scope returned undefined');
    }

    adapter.emitConnectionChange(true);
    adapter.emitMeta(makeMeta(5_000, 'Active Event'));
    adapter.emitBracket(makeBracket(5_000, 'ActivePilot'));
    adapter.emitActiveHeat(makeActiveHeat(5_000, 2));
    expect(feed.status.value).toBe('live');

    adapter.emitMeta(null);
    expect(feed.status.value).toBe('offline');
    expect(feed.meta.value).toBeNull();
    expect(feed.bracket.value).toBeNull();
    expect(feed.activeHeat.value).toBeNull();

    adapter.emitMeta(makeMeta(1_000, 'Fresh Event'));
    expect(feed.status.value).toBe('live');
    expect(feed.meta.value?.title).toBe('Fresh Event');

    scope.stop();
  });

  it('transitions from live to offline on heartbeat timeout and recovers on fresh meta', () => {
    vi.useFakeTimers();
    try {
      const baseMicros = unixMicros(1_700_000_000_000_000);
      const clock = new FakeClock(baseMicros);
      const adapter = new FakeRaceFeedAdapter();
      const { feed, stop } = mountFeed(adapter, {
        clock,
        staleAfterMs: DEFAULT_LIVE_STALE_TIMEOUT_MS,
        checkIntervalMs: DEFAULT_STALE_CHECK_INTERVAL_MS,
      });

      adapter.emitConnectionChange(true);
      adapter.emitMeta(makeMeta(baseMicros, 'Heartbeat Event'));
      expect(feed.status.value).toBe('live');
      expect(feed.isStale.value).toBe(false);

      clock.advanceMs(DEFAULT_LIVE_STALE_TIMEOUT_MS);
      vi.advanceTimersByTime(DEFAULT_STALE_CHECK_INTERVAL_MS);
      expect(feed.status.value).toBe('live');
      expect(feed.isStale.value).toBe(false);

      clock.advanceMs(1);
      vi.advanceTimersByTime(DEFAULT_STALE_CHECK_INTERVAL_MS);
      expect(feed.isStale.value).toBe(true);
      expect(feed.status.value).toBe('offline');

      adapter.emitMeta(makeMeta(clock.now(), 'Heartbeat Event'));
      expect(feed.isStale.value).toBe(false);
      expect(feed.status.value).toBe('live');

      stop();
    } finally {
      vi.useRealTimers();
    }
  });

  it('stays reconnecting for the grace window on transient disconnect and preserves live data', () => {
    vi.useFakeTimers();
    try {
      const baseMicros = unixMicros(1_700_000_000_000_000);
      const clock = new FakeClock(baseMicros);
      const adapter = new FakeRaceFeedAdapter();
      const { feed, stop } = mountFeed(adapter, { clock });

      adapter.emitConnectionChange(true);
      adapter.emitMeta(makeMeta(baseMicros, 'Grace Event'));
      adapter.emitBracket(makeBracket(baseMicros, 'GracePilot'));
      adapter.emitActiveHeat(makeActiveHeat(baseMicros, 2));
      expect(feed.status.value).toBe('live');

      adapter.emitConnectionChange(false);
      expect(feed.status.value).toBe('reconnecting');
      expect(feed.meta.value?.title).toBe('Grace Event');
      expect(feed.bracket.value?.timeTrials[0]?.pilotName).toBe('GracePilot');
      expect(feed.activeHeat.value?.heatNumber).toBe(2);

      // Repeated disconnect notifications must not extend the original grace window.
      clock.advanceMs(5_000);
      vi.advanceTimersByTime(5_000);
      adapter.emitConnectionChange(false);
      expect(feed.status.value).toBe('reconnecting');

      clock.advanceMs(DEFAULT_RECONNECT_GRACE_MS - 5_000);
      vi.advanceTimersByTime(DEFAULT_RECONNECT_GRACE_MS - 5_000);
      expect(feed.status.value).toBe('reconnecting');

      clock.advanceMs(1);
      vi.advanceTimersByTime(1);
      expect(feed.status.value).toBe('offline');

      // Reconnecting restores live immediately.
      adapter.emitConnectionChange(true);
      expect(feed.status.value).toBe('live');

      stop();
    } finally {
      vi.useRealTimers();
    }
  });

  it('clears reconnect grace immediately on reconnect and flips offline immediately when inactive or empty', () => {
    vi.useFakeTimers();
    try {
      const baseMicros = unixMicros(1_700_000_000_000_000);
      const clock = new FakeClock(baseMicros);
      const adapter = new FakeRaceFeedAdapter();
      const { feed, stop } = mountFeed(adapter, { clock });

      adapter.emitConnectionChange(true);
      adapter.emitMeta(makeMeta(baseMicros, 'Recoverable'));
      adapter.emitConnectionChange(false);
      expect(feed.status.value).toBe('reconnecting');

      clock.advanceMs(3_000);
      vi.advanceTimersByTime(3_000);
      adapter.emitConnectionChange(true);
      expect(feed.status.value).toBe('live');

      // Old grace timer must have been cancelled.
      clock.advanceMs(DEFAULT_RECONNECT_GRACE_MS + 1);
      vi.advanceTimersByTime(DEFAULT_RECONNECT_GRACE_MS + 1);
      expect(feed.status.value).toBe('live');

      // Inactive meta drops straight to offline on disconnect.
      adapter.emitMeta({ ...makeMeta(clock.now(), 'Ended'), active: false });
      adapter.emitConnectionChange(false);
      expect(feed.status.value).toBe('offline');

      // Null meta drops straight to offline on disconnect.
      adapter.emitConnectionChange(true);
      adapter.emitMeta(null);
      adapter.emitConnectionChange(false);
      expect(feed.status.value).toBe('offline');

      stop();
    } finally {
      vi.useRealTimers();
    }
  });

  it('flips offline immediately on disconnect when reconnectGraceMs is 0 or meta is stale', () => {
    vi.useFakeTimers();
    try {
      const baseMicros = unixMicros(1_700_000_000_000_000);
      const clock = new FakeClock(baseMicros);
      const zeroGraceAdapter = new FakeRaceFeedAdapter();
      const zeroGrace = mountFeed(zeroGraceAdapter, { clock, reconnectGraceMs: 0 });
      zeroGraceAdapter.emitConnectionChange(true);
      zeroGraceAdapter.emitMeta(makeMeta(baseMicros, 'Zero Grace'));
      zeroGraceAdapter.emitConnectionChange(false);
      expect(zeroGrace.feed.status.value).toBe('offline');
      zeroGrace.stop();

      const staleAdapter = new FakeRaceFeedAdapter();
      const staleFeed = mountFeed(staleAdapter, { clock });
      staleAdapter.emitConnectionChange(true);
      staleAdapter.emitMeta(makeMeta(baseMicros, 'Stale Active'));
      clock.advanceMs(DEFAULT_LIVE_STALE_TIMEOUT_MS + 1);
      staleAdapter.emitConnectionChange(false);
      expect(staleFeed.feed.status.value).toBe('offline');
      staleFeed.stop();
    } finally {
      vi.useRealTimers();
    }
  });
});

describe('isMetaStale', () => {
  const baseMicros = unixMicros(1_700_000_000_000_000);

  it('evaluates null, inactive, fresh, boundary, overdue, and infinite thresholds', () => {
    const activeMeta = makeMeta(baseMicros, 'Live');
    const inactiveMeta: LiveEventMeta = { ...activeMeta, active: false };

    expect(isMetaStale(null, unixMicros(baseMicros + 500_000_000))).toBe(false);
    expect(isMetaStale(inactiveMeta, unixMicros(baseMicros + 500_000_000))).toBe(false);
    expect(isMetaStale(activeMeta, unixMicros(baseMicros + 60_000_000))).toBe(false);
    expect(isMetaStale(activeMeta, unixMicros(baseMicros + 180_000_000))).toBe(false);
    expect(isMetaStale(activeMeta, unixMicros(baseMicros + 180_001_000))).toBe(true);
    expect(
      isMetaStale(activeMeta, unixMicros(baseMicros + 999_000_000_000), Number.POSITIVE_INFINITY),
    ).toBe(false);
  });
});
