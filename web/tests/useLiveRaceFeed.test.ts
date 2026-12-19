import { effectScope } from 'vue';
import { describe, expect, it } from 'vitest';
import { FakeRaceFeedAdapter } from '../src/adapters/fakeAdapter';
import { unixMicros } from '../src/clock';
import { useLiveRaceFeed } from '../src/composables/useLiveRaceFeed';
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
    const scope = effectScope();
    const feed = scope.run(() => useLiveRaceFeed(adapter));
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
    const scope = effectScope();
    const feed = scope.run(() => useLiveRaceFeed(adapter));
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
    const scope = effectScope();
    const feed = scope.run(() => useLiveRaceFeed(adapter));
    if (feed === undefined) {
      throw new Error('useLiveRaceFeed scope returned undefined');
    }

    adapter.emitConnectionChange(true);
    adapter.emitMeta(makeMeta(5_000, 'Run 1 Event'));
    adapter.emitBracket(makeBracket(5_000, 'Run1Pilot'));
    adapter.emitActiveHeat(makeActiveHeat(5_000, 4));

    adapter.emitConnectionChange(false);
    expect(feed.status.value).toBe('offline');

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
    const scope = effectScope();
    const feed = scope.run(() => useLiveRaceFeed(adapter));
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
});
