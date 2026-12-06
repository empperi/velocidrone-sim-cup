import { afterEach, describe, expect, it, vi } from 'vitest';
import { FakeRaceFeedAdapter } from '../src/adapters/fakeAdapter';
import { FirebaseRtdbAdapter, type EventSourceLike } from '../src/adapters/firebaseRtdbAdapter';
import { LocalWebSocketAdapter, type WebSocketLike } from '../src/adapters/localWsAdapter';
import {
  parseEventResult,
  parseLiveBracketState,
  parseLiveFeedMessage,
} from '../src/adapters/parsers';
import { selectLiveAdapter } from '../src/composables/useLiveRaceFeed';
import type { LiveActiveHeat } from '../src/generated/LiveActiveHeat';
import type { LiveBracketState } from '../src/generated/LiveBracketState';
import type { LiveEventMeta } from '../src/generated/LiveEventMeta';

class FakeEventTarget {
  private readonly listeners = new Map<string, Array<(event: Event) => void>>();

  public addEventListener(type: string, listener: (event: Event) => void): void {
    const existing = this.listeners.get(type) ?? [];
    this.listeners.set(type, [...existing, listener]);
  }

  public emit(type: string, event: Event): void {
    const handlers = this.listeners.get(type) ?? [];
    handlers.forEach((handler) => handler(event));
  }
}

class FakeWebSocket extends FakeEventTarget implements WebSocketLike {
  public closed = false;

  public close(): void {
    this.closed = true;
  }

  public triggerOpen(): void {
    this.emit('open', new Event('open'));
  }

  public triggerMessage(data: unknown): void {
    this.emit('message', new MessageEvent('message', { data }));
  }

  public triggerClose(): void {
    this.emit('close', new CloseEvent('close'));
  }
}

class FakeEventSource extends FakeEventTarget implements EventSourceLike {
  public closed = false;

  public close(): void {
    this.closed = true;
  }
}

const SAMPLE_META: LiveEventMeta = {
  eventId: '03-live',
  title: 'Night Finals',
  trackName: 'Arena',
  phase: 'finalsRunning',
  active: true,
  updatedAt: 1_700_000_000_000_000,
};

const SAMPLE_BRACKET: LiveBracketState = {
  timeTrials: [],
  finals: [],
  updatedAt: 1_700_000_000_000_000,
};

const SAMPLE_HEAT: LiveActiveHeat = {
  finalIndex: 0,
  heatNumber: 2,
  phase: 'finalsRunning',
  countdown: null,
  raceActive: true,
  pilots: [
    {
      pilotName: 'VortexFPV',
      uid: 1001,
      position: 1,
      lap: 2,
      gate: 7,
      timeMs: 31_400,
      finished: false,
      colour: '#22d3ee',
    },
  ],
  updatedAt: 1_700_000_000_000_000,
};

describe('parseLiveFeedMessage', () => {
  it('parses valid meta, bracket, and activeHeat frames and rejects malformed JSON', () => {
    const metaMsg = parseLiveFeedMessage(JSON.stringify({ type: 'meta', payload: SAMPLE_META }));
    const bracketMsg = parseLiveFeedMessage(JSON.stringify({ kind: 'bracket', payload: SAMPLE_BRACKET }));
    const clearHeatMsg = parseLiveFeedMessage(JSON.stringify({ type: 'activeHeat', payload: null }));

    expect(metaMsg).toEqual({ kind: 'meta', payload: SAMPLE_META });
    expect(bracketMsg).toEqual({ kind: 'bracket', payload: SAMPLE_BRACKET });
    expect(clearHeatMsg).toEqual({ kind: 'activeHeat', payload: null });
    expect(parseLiveFeedMessage('{not json')).toBeNull();
    expect(parseLiveFeedMessage(JSON.stringify({ kind: 'meta', payload: { active: 'bad' } }))).toBeNull();
  });
});

describe('parseEventResult', () => {
  it('accepts schemaVersion 1 and rejects unsupported schema versions', () => {
    const baseResult = {
      schemaVersion: 1,
      event: {
        eventId: '01-opener',
        title: 'Round 1',
        trackName: 'Arena',
        finals: {
          targetGroupSize: 4,
          heatsPerFinal: 3,
          pointsTable: [10, 8, 6, 4],
          tieBreakByTimeTrialRank: true,
        },
      },
      completedAt: 1_700_000_000_000_000,
      timeTrials: [],
      finals: [],
      overallStandings: [],
    };

    expect(parseEventResult(baseResult)).not.toBeNull();
    expect(parseEventResult({ ...baseResult, schemaVersion: 2 })).toBeNull();
    expect(parseEventResult({ ...baseResult, schemaVersion: 0 })).toBeNull();
  });
});

describe('LocalWebSocketAdapter', () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it('dispatches parsed messages and reconnects on socket close until unsubscribed', () => {
    vi.useFakeTimers();
    const sockets: FakeWebSocket[] = [];
    const adapter = new LocalWebSocketAdapter({
      url: 'ws://127.0.0.1:9000/ws',
      reconnectDelayMs: 500,
      createWebSocket: () => {
        const ws = new FakeWebSocket();
        sockets.push(ws);
        return ws;
      },
    });

    const receivedMeta: LiveEventMeta[] = [];
    const receivedHeats: Array<LiveActiveHeat | null> = [];
    const connections: boolean[] = [];

    const unsubscribe = adapter.subscribe({
      onMeta: (m) => receivedMeta.push(m),
      onBracket: () => undefined,
      onActiveHeat: (h) => receivedHeats.push(h),
      onConnectionChange: (c) => connections.push(c),
    });

    expect(sockets).toHaveLength(1);
    sockets[0]?.triggerOpen();
    sockets[0]?.triggerMessage(JSON.stringify({ kind: 'meta', payload: SAMPLE_META }));
    sockets[0]?.triggerMessage(JSON.stringify({ kind: 'activeHeat', payload: SAMPLE_HEAT }));
    expect(connections).toEqual([true]);
    expect(receivedMeta).toEqual([SAMPLE_META]);
    expect(receivedHeats).toEqual([SAMPLE_HEAT]);

    sockets[0]?.triggerClose();
    expect(connections).toEqual([true, false]);

    vi.advanceTimersByTime(500);
    expect(sockets).toHaveLength(2);

    unsubscribe();
    expect(sockets[1]?.closed).toBe(true);
    sockets[1]?.triggerClose();
    vi.advanceTimersByTime(1000);
    expect(sockets).toHaveLength(2);
  });
});

function requireDefined<T>(value: T | undefined): T {
  if (value === undefined) {
    throw new Error('Expected test value to be defined');
  }
  return value;
}

describe('FirebaseRtdbAdapter & FakeRaceFeedAdapter', () => {
  it('parses RTDB SSE put snapshots for /live.json', () => {
    const created: FakeEventSource[] = [];
    const adapter = new FirebaseRtdbAdapter({
      rtdbUrl: 'https://demo.firebaseio.com/',
      createEventSource: () => {
        const source = new FakeEventSource();
        created.push(source);
        return source;
      },
    });

    const metas: LiveEventMeta[] = [];
    const brackets: LiveBracketState[] = [];
    const heats: Array<LiveActiveHeat | null> = [];
    const connections: boolean[] = [];

    const unsubscribe = adapter.subscribe({
      onMeta: (m) => metas.push(m),
      onBracket: (b) => brackets.push(b),
      onActiveHeat: (h) => heats.push(h),
      onConnectionChange: (c) => connections.push(c),
    });

    created[0]?.emit('open', new Event('open'));
    created[0]?.emit(
      'put',
      new MessageEvent('put', {
        data: JSON.stringify({
          path: '/',
          data: {
            meta: SAMPLE_META,
            standings_and_bracket: SAMPLE_BRACKET,
            active_heat: SAMPLE_HEAT,
          },
        }),
      }),
    );

    expect(connections).toEqual([true]);
    expect(metas).toEqual([SAMPLE_META]);
    expect(brackets).toEqual([SAMPLE_BRACKET]);
    expect(heats).toEqual([SAMPLE_HEAT]);

    unsubscribe();
    expect(created[0]?.closed).toBe(true);
  });

  it('normalizes RTDB missing arrays, omitted null fields, and root active_heat clears', () => {
    expect(parseLiveBracketState({ updatedAt: 1_700_000_000_000_000 })).toBeNull();

    const created: FakeEventSource[] = [];
    const adapter = new FirebaseRtdbAdapter({
      rtdbUrl: 'https://demo.firebaseio.com',
      createEventSource: () => {
        const source = new FakeEventSource();
        created.push(source);
        return source;
      },
    });

    const brackets: LiveBracketState[] = [];
    const heats: Array<LiveActiveHeat | null> = [];
    adapter.subscribe({
      onMeta: () => undefined,
      onBracket: (b) => brackets.push(b),
      onActiveHeat: (h) => heats.push(h),
      onConnectionChange: () => undefined,
    });

    created[0]?.emit(
      'put',
      new MessageEvent('put', {
        data: JSON.stringify({
          path: '/',
          data: {
            meta: SAMPLE_META,
            standings_and_bracket: { updatedAt: 1_700_000_000_000_000 },
            active_heat: {
              heatNumber: 1,
              phase: 'timeTrials',
              raceActive: true,
              updatedAt: 1_700_000_000_000_000,
            },
          },
        }),
      }),
    );

    expect(brackets[0]).toEqual({
      timeTrials: [],
      finals: [],
      updatedAt: 1_700_000_000_000_000,
    });
    expect(heats[0]).toEqual({
      finalIndex: null,
      heatNumber: 1,
      phase: 'timeTrials',
      countdown: null,
      raceActive: true,
      pilots: [],
      updatedAt: 1_700_000_000_000_000,
    });

    created[0]?.emit(
      'put',
      new MessageEvent('put', {
        data: JSON.stringify({
          path: '/',
          data: {
            meta: SAMPLE_META,
            standings_and_bracket: { updatedAt: 1_700_000_001_000_000 },
          },
        }),
      }),
    );
    expect(heats[1]).toBeNull();
  });

  it('normalizes numeric-keyed RTDB bracket objects into integer-sorted arrays with nullable defaults', () => {
    const created: FakeEventSource[] = [];
    const adapter = new FirebaseRtdbAdapter({
      rtdbUrl: 'https://demo.firebaseio.com',
      createEventSource: () => {
        const source = new FakeEventSource();
        created.push(source);
        return source;
      },
    });

    const brackets: LiveBracketState[] = [];
    adapter.subscribe({
      onMeta: () => undefined,
      onBracket: (b) => brackets.push(b),
      onActiveHeat: () => undefined,
      onConnectionChange: () => undefined,
    });

    const source = requireDefined(created[0]);
    source.emit(
      'put',
      new MessageEvent('put', {
        data: JSON.stringify({
          path: '/standings_and_bracket',
          data: {
            timeTrials: {
              '10': {
                rank: 2,
                pilotName: 'PilotTen',
                metric: { kind: 'singleLap', bestLapMs: 19_000 },
                runsCount: 1,
                achievedAt: 200_000,
              },
              '2': {
                rank: 1,
                pilotName: 'PilotTwo',
                metric: { kind: 'singleLap', bestLapMs: 18_000 },
                runsCount: 1,
                achievedAt: 100_000,
              },
            },
            finals: {
              '0': {
                finalIndex: 0,
                label: 'A-Final',
                heatsTotal: 3,
                heatsCompleted: 1,
                advanceCount: 0,
                completed: false,
                standings: {
                  '0': {
                    pilotName: 'PilotTwo',
                    timeTrialRank: 1,
                    origin: 'directSeed',
                    heatResults: {
                      '0': {
                        heatNumber: 1,
                        points: 0,
                        lapsCompleted: 0,
                        gateReached: 0,
                        finished: false,
                        dns: true,
                      },
                    },
                    totalPoints: 0,
                    rankInFinal: 1,
                    advanced: false,
                  },
                },
              },
            },
            updatedAt: 1_700_000_002_000_000,
          },
        }),
      }),
    );

    const parsedBracket = requireDefined(brackets[0]);
    expect(parsedBracket.timeTrials.map((t) => t.pilotName)).toEqual(['PilotTwo', 'PilotTen']);
    expect(requireDefined(parsedBracket.timeTrials[0]).uid).toBeNull();
    expect(requireDefined(parsedBracket.timeTrials[0]).bestLapMs).toBeNull();

    const standing = requireDefined(requireDefined(parsedBracket.finals[0]).standings[0]);
    expect(standing.uid).toBeNull();
    expect(requireDefined(standing.heatResults[0]).position).toBeNull();
    expect(requireDefined(standing.heatResults[0]).totalTimeMs).toBeNull();
  });

  it('normalizes numeric-keyed RTDB active_heat objects with nullable defaults', () => {
    const created: FakeEventSource[] = [];
    const adapter = new FirebaseRtdbAdapter({
      rtdbUrl: 'https://demo.firebaseio.com',
      createEventSource: () => {
        const source = new FakeEventSource();
        created.push(source);
        return source;
      },
    });

    const heats: Array<LiveActiveHeat | null> = [];
    adapter.subscribe({
      onMeta: () => undefined,
      onBracket: () => undefined,
      onActiveHeat: (h) => heats.push(h),
      onConnectionChange: () => undefined,
    });

    const source = requireDefined(created[0]);
    source.emit(
      'patch',
      new MessageEvent('patch', {
        data: JSON.stringify({
          path: '/active_heat',
          data: {
            heatNumber: 3,
            phase: 'finalsRunning',
            raceActive: false,
            pilots: {
              '1': {
                pilotName: 'SecondPilot',
                position: 2,
                lap: 1,
                gate: 3,
                timeMs: 12_000,
                finished: false,
                colour: '#f59e0b',
              },
              '0': {
                pilotName: 'FirstPilot',
                uid: 42,
                position: 1,
                lap: 1,
                gate: 5,
                timeMs: 11_000,
                finished: false,
                colour: '#22d3ee',
              },
            },
            updatedAt: 1_700_000_003_000_000,
          },
        }),
      }),
    );

    const parsedHeat = heats[0];
    expect(parsedHeat).not.toBeNull();
    if (parsedHeat !== null && parsedHeat !== undefined) {
      expect(parsedHeat.finalIndex).toBeNull();
      expect(parsedHeat.countdown).toBeNull();
      expect(parsedHeat.pilots.map((p) => p.pilotName)).toEqual(['FirstPilot', 'SecondPilot']);
      expect(requireDefined(parsedHeat.pilots[1]).uid).toBeNull();
    }
  });

  it('tracks FakeRaceFeedAdapter subscribers and selects adapters by query string', () => {
    const fake = new FakeRaceFeedAdapter();
    const unsub = fake.subscribe({
      onMeta: () => undefined,
      onBracket: () => undefined,
      onActiveHeat: () => undefined,
      onConnectionChange: () => undefined,
    });
    expect(fake.activeSubscriberCount()).toBe(1);
    unsub();
    expect(fake.activeSubscriberCount()).toBe(0);

    expect(selectLiveAdapter('?ws=ws://localhost:9000/ws', 'localhost')).toBeInstanceOf(LocalWebSocketAdapter);
    expect(selectLiveAdapter('?source=local', '192.168.1.10')).toBeInstanceOf(LocalWebSocketAdapter);
    expect(selectLiveAdapter('?rtdb=https://demo.firebaseio.com', 'localhost')).toBeInstanceOf(FirebaseRtdbAdapter);
    expect(selectLiveAdapter('', 'localhost', 'https://env.firebaseio.com')).toBeInstanceOf(FirebaseRtdbAdapter);
    expect(selectLiveAdapter('', 'localhost')).toBeInstanceOf(LocalWebSocketAdapter);
  });
});
