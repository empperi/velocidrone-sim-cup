import { afterEach, describe, expect, it, vi } from 'vitest';
import { FakeRaceFeedAdapter } from '../src/adapters/fakeAdapter';
import {
  affectedLiveSubtrees,
  FirebaseRtdbAdapter,
  type EventSourceLike,
} from '../src/adapters/firebaseRtdbAdapter';
import {
  applyRtdbTreeEvent,
  FirebaseCupAdapter,
  StaticCupAdapter,
  type LoadedCupDataset,
} from '../src/adapters/firebaseCupAdapter';
import { LocalWebSocketAdapter, type WebSocketLike } from '../src/adapters/localWsAdapter';
import {
  normalizeCupConfig,
  normalizeEventResult,
  parseCupConfig,
  parseEventResult,
  parseLiveBracketState,
  parseLiveFeedMessage,
} from '../src/adapters/parsers';
import {
  computeSseReconnectDelayMs,
  DEFAULT_SSE_BASE_RETRY_MS,
  DEFAULT_SSE_MAX_RETRY_MS,
  DEFAULT_SSE_STALL_TIMEOUT_MS,
  subscribeRtdbSseStream,
  type OnlineEventTargetLike,
  type VisibilityEventTargetLike,
} from '../src/adapters/rtdbSseStream';
import { buildRtdbEndpointUrl } from '../src/adapters/rtdbUrl';
import { FakeClock, unixMicros } from '../src/clock';
import { selectLiveAdapter } from '../src/composables/useLiveRaceFeed';
import type { CupConfig } from '../src/generated/CupConfig';
import type { EventResult } from '../src/generated/EventResult';
import type { LiveActiveHeat } from '../src/generated/LiveActiveHeat';
import type { LiveBracketState } from '../src/generated/LiveBracketState';
import type { LiveEventMeta } from '../src/generated/LiveEventMeta';

class FakeEventTarget {
  private readonly listeners = new Map<string, Array<(event: Event) => void>>();

  public addEventListener(type: string, listener: (event: Event) => void): void {
    const existing = this.listeners.get(type) ?? [];
    this.listeners.set(type, [...existing, listener]);
  }

  public removeEventListener(type: string, listener: (event: Event) => void): void {
    const existing = this.listeners.get(type) ?? [];
    this.listeners.set(
      type,
      existing.filter((handler) => handler !== listener),
    );
  }

  public listenerCount(type: string): number {
    return (this.listeners.get(type) ?? []).length;
  }

  public emit(type: string, event: Event): void {
    const handlers = this.listeners.get(type) ?? [];
    handlers.forEach((handler) => handler(event));
  }
}

class FakeWakeTarget implements OnlineEventTargetLike {
  private readonly listeners = new Map<string, Array<() => void>>();

  public addEventListener(type: string, listener: () => void): void {
    const existing = this.listeners.get(type) ?? [];
    this.listeners.set(type, [...existing, listener]);
  }

  public removeEventListener(type: string, listener: () => void): void {
    const existing = this.listeners.get(type) ?? [];
    this.listeners.set(
      type,
      existing.filter((handler) => handler !== listener),
    );
  }

  public listenerCount(type: string): number {
    return (this.listeners.get(type) ?? []).length;
  }

  public trigger(type: string): void {
    (this.listeners.get(type) ?? []).forEach((handler) => handler());
  }
}

class FakeDocumentTarget extends FakeWakeTarget implements VisibilityEventTargetLike {
  public visibilityState = 'visible';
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
  public readyState?: number | undefined;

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

    const receivedMeta: Array<LiveEventMeta | null> = [];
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

    const metas: Array<LiveEventMeta | null> = [];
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
    expect(requireDefined(standing.heatResults[0]).bestLapMs).toBeNull();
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

  it('uses buildRtdbEndpointUrl for emulator ?ns= URLs in FirebaseRtdbAdapter', () => {
    const urls: string[] = [];
    const adapter = new FirebaseRtdbAdapter({
      rtdbUrl: 'http://127.0.0.1:9005?ns=demo-velocidrone-sim-cup-default-rtdb',
      createEventSource: (url) => {
        urls.push(url);
        return new FakeEventSource();
      },
    });
    adapter.subscribe({
      onMeta: () => undefined,
      onBracket: () => undefined,
      onActiveHeat: () => undefined,
      onConnectionChange: () => undefined,
    });
    expect(urls).toEqual([
      'http://127.0.0.1:9005/live.json?ns=demo-velocidrone-sim-cup-default-rtdb',
    ]);
  });

  it('emits null meta and clears active heat on empty or cleared RTDB snapshots', () => {
    const created: FakeEventSource[] = [];
    const adapter = new FirebaseRtdbAdapter({
      rtdbUrl: 'https://demo.firebaseio.com',
      createEventSource: () => {
        const source = new FakeEventSource();
        created.push(source);
        return source;
      },
    });

    const metas: Array<LiveEventMeta | null> = [];
    const heats: Array<LiveActiveHeat | null> = [];
    adapter.subscribe({
      onMeta: (m) => metas.push(m),
      onBracket: () => undefined,
      onActiveHeat: (h) => heats.push(h),
      onConnectionChange: () => undefined,
    });

    const source = requireDefined(created[0]);
    source.emit(
      'put',
      new MessageEvent('put', {
        data: JSON.stringify({ path: '/', data: null }),
      }),
    );
    expect(metas).toEqual([null]);
    expect(heats).toEqual([null]);

    source.emit(
      'put',
      new MessageEvent('put', {
        data: JSON.stringify({
          path: '/',
          data: { standings_and_bracket: SAMPLE_BRACKET },
        }),
      }),
    );
    expect(metas).toEqual([null, null]);

    source.emit(
      'put',
      new MessageEvent('put', {
        data: JSON.stringify({
          path: '/',
          data: { meta: null },
        }),
      }),
    );
    expect(metas).toEqual([null, null, null]);

    source.emit(
      'put',
      new MessageEvent('put', {
        data: JSON.stringify({ path: '/meta', data: null }),
      }),
    );
    expect(metas).toEqual([null, null, null, null]);
  });
});

const SAMPLE_CUP_CONFIG: CupConfig = {
  cupId: '2026-winter',
  title: '2026 Winter Cup',
  pointsByOverallRank: [25, 20, 16],
  participationPoints: 2,
  dropWorstNRaces: 1,
  timeTrialFirstBonus: 1,
  pilotAliases: {},
};

const SAMPLE_EVENT_RESULT: EventResult = {
  schemaVersion: 1,
  event: {
    eventId: '01-opener',
    title: 'Round 1 Opener',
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
  overallStandings: [
    {
      overallRank: 1,
      pilotName: 'VortexFPV',
      uid: 1001,
      timeTrialRank: 1,
      finalReached: 0,
      finalPoints: 10,
      bestRaceLapMs: 17_840,
    },
  ],
};

describe('buildRtdbEndpointUrl', () => {
  it('appends jsonPath cleanly and preserves query parameters such as ?ns=', () => {
    expect(buildRtdbEndpointUrl('https://demo.firebaseio.com/', '/live.json')).toBe(
      'https://demo.firebaseio.com/live.json',
    );
    expect(buildRtdbEndpointUrl('https://demo.firebaseio.com', '/cups.json')).toBe(
      'https://demo.firebaseio.com/cups.json',
    );
    expect(
      buildRtdbEndpointUrl(
        'http://127.0.0.1:9005?ns=demo-velocidrone-sim-cup-default-rtdb',
        '/cups.json',
      ),
    ).toBe('http://127.0.0.1:9005/cups.json?ns=demo-velocidrone-sim-cup-default-rtdb');
    expect(
      buildRtdbEndpointUrl(
        'https://example.com/subpath/?ns=my-ns',
        'live.json',
      ),
    ).toBe('https://example.com/subpath/live.json?ns=my-ns');
  });
});

describe('CupConfig and RTDB normalization', () => {
  it('parses CupConfig and normalizes omitted empty arrays and numeric-keyed maps', () => {
    expect(parseCupConfig(SAMPLE_CUP_CONFIG)).toEqual(SAMPLE_CUP_CONFIG);
    expect(parseCupConfig({ cupId: 'bad' })).toBeNull();

    const normalizedConfig = parseCupConfig(
      normalizeCupConfig({
        cupId: '2026-empty',
        title: 'Empty Points Cup',
        participationPoints: 2,
        dropWorstNRaces: 0,
        timeTrialFirstBonus: 1,
      }),
    );
    expect(normalizedConfig?.pointsByOverallRank).toEqual([]);

    const normalizedMappedConfig = parseCupConfig(
      normalizeCupConfig({
        ...SAMPLE_CUP_CONFIG,
        pointsByOverallRank: { '1': 20, '0': 25 },
      }),
    );
    expect(normalizedMappedConfig?.pointsByOverallRank).toEqual([25, 20]);

    const normalizedRace = parseEventResult(
      normalizeEventResult({
        schemaVersion: 1,
        event: {
          eventId: '02-empty',
          title: 'Round 2',
          trackName: 'Arena',
          finals: {
            targetGroupSize: 4,
            heatsPerFinal: 3,
            tieBreakByTimeTrialRank: true,
          },
        },
        completedAt: 1_700_000_005_000_000,
        overallStandings: {
          '0': {
            overallRank: 1,
            pilotName: 'NoUidPilot',
            timeTrialRank: 1,
            finalReached: 0,
            finalPoints: 10,
          },
        },
      }),
    );
    const parsedRace = requireDefined(normalizedRace ?? undefined);
    expect(parsedRace.event.finals.pointsTable).toEqual([]);
    expect(parsedRace.timeTrials).toEqual([]);
    expect(parsedRace.finals).toEqual([]);
    expect(requireDefined(parsedRace.overallStandings[0]).uid).toBeNull();
    expect(requireDefined(parsedRace.overallStandings[0]).bestRaceLapMs).toBeNull();
  });

  it('parses legacy omitted and populated numeric bestLapMs / bestRaceLapMs fields', () => {
    const legacyResult = parseEventResult({
      ...SAMPLE_EVENT_RESULT,
      finals: [
        {
          finalIndex: 0,
          label: 'A-Final',
          heatsTotal: 1,
          heatsCompleted: 1,
          advanceCount: 0,
          completed: true,
          standings: [
            {
              pilotName: 'VortexFPV',
              uid: 1001,
              timeTrialRank: 1,
              origin: 'directSeed',
              heatResults: [
                {
                  heatNumber: 1,
                  position: 1,
                  points: 10,
                  totalTimeMs: 52_000,
                  lapsCompleted: 3,
                  gateReached: 18,
                  finished: true,
                  dns: false,
                },
              ],
              totalPoints: 10,
              rankInFinal: 1,
              advanced: false,
            },
          ],
        },
      ],
      overallStandings: [
        {
          overallRank: 1,
          pilotName: 'VortexFPV',
          uid: 1001,
          timeTrialRank: 1,
          finalReached: 0,
          finalPoints: 10,
        },
      ],
    });
    const legacyParsed = requireDefined(legacyResult ?? undefined);
    const legacyHeat = requireDefined(
      requireDefined(requireDefined(legacyParsed.finals[0]).standings[0]).heatResults[0],
    );
    expect(legacyHeat.bestLapMs).toBeNull();
    expect(requireDefined(legacyParsed.overallStandings[0]).bestRaceLapMs).toBeNull();

    const populatedResult = parseEventResult({
      ...SAMPLE_EVENT_RESULT,
      finals: [
        {
          finalIndex: 0,
          label: 'A-Final',
          heatsTotal: 1,
          heatsCompleted: 1,
          advanceCount: 0,
          completed: true,
          standings: [
            {
              pilotName: 'VortexFPV',
              uid: 1001,
              timeTrialRank: 1,
              origin: 'directSeed',
              heatResults: [
                {
                  heatNumber: 1,
                  position: 1,
                  points: 10,
                  totalTimeMs: 52_000,
                  lapsCompleted: 3,
                  gateReached: 18,
                  finished: true,
                  dns: false,
                  bestLapMs: 17_125,
                },
              ],
              totalPoints: 10,
              rankInFinal: 1,
              advanced: false,
            },
          ],
        },
      ],
      overallStandings: [
        {
          overallRank: 1,
          pilotName: 'VortexFPV',
          uid: 1001,
          timeTrialRank: 1,
          finalReached: 0,
          finalPoints: 10,
          bestRaceLapMs: 17_125,
        },
      ],
    });
    const populatedParsed = requireDefined(populatedResult ?? undefined);
    const populatedHeat = requireDefined(
      requireDefined(requireDefined(populatedParsed.finals[0]).standings[0]).heatResults[0],
    );
    expect(populatedHeat.bestLapMs).toBe(17_125);
    expect(requireDefined(populatedParsed.overallStandings[0]).bestRaceLapMs).toBe(17_125);

    expect(
      parseEventResult({
        ...SAMPLE_EVENT_RESULT,
        overallStandings: [
          {
            ...SAMPLE_EVENT_RESULT.overallStandings[0],
            bestRaceLapMs: 'bad',
          },
        ],
      }),
    ).toBeNull();
  });

  it('parses legacy omitted dq/adjustmentNote/pilotAliases and validates explicit overrides', () => {
    const legacyConfig = parseCupConfig({
      cupId: 'legacy-cup',
      title: 'Legacy Cup',
      pointsByOverallRank: [25, 20],
      participationPoints: 2,
      dropWorstNRaces: 0,
      timeTrialFirstBonus: 1,
    });
    expect(legacyConfig?.pilotAliases).toEqual({});

    const normalizedNullAliases = parseCupConfig(
      normalizeCupConfig({
        ...SAMPLE_CUP_CONFIG,
        pilotAliases: null,
      }),
    );
    expect(normalizedNullAliases?.pilotAliases).toEqual({});

    const aliasedConfig = parseCupConfig({
      ...SAMPLE_CUP_CONFIG,
      pilotAliases: { oldname: 'NewName', 'uid:10': 'CanonicalTen' },
    });
    expect(aliasedConfig?.pilotAliases).toEqual({
      oldname: 'NewName',
      'uid:10': 'CanonicalTen',
    });

    expect(parseCupConfig({ ...SAMPLE_CUP_CONFIG, pilotAliases: 'bad' })).toBeNull();
    expect(parseCupConfig({ ...SAMPLE_CUP_CONFIG, pilotAliases: { bad: 123 } })).toBeNull();

    const makeResultWithHeat = (heat: Record<string, unknown>): Record<string, unknown> => ({
      ...SAMPLE_EVENT_RESULT,
      finals: [
        {
          finalIndex: 0,
          label: 'A-Final',
          heatsTotal: 1,
          heatsCompleted: 1,
          advanceCount: 0,
          completed: true,
          standings: [
            {
              pilotName: 'VortexFPV',
              uid: 1001,
              timeTrialRank: 1,
              origin: 'directSeed',
              heatResults: [
                {
                  heatNumber: 1,
                  position: 1,
                  points: 0,
                  totalTimeMs: 52_000,
                  lapsCompleted: 3,
                  gateReached: 18,
                  finished: true,
                  dns: false,
                  bestLapMs: 17_125,
                  ...heat,
                },
              ],
              totalPoints: 0,
              rankInFinal: 1,
              advanced: false,
            },
          ],
        },
      ],
    });

    const legacyParsed = requireDefined(parseEventResult(makeResultWithHeat({})) ?? undefined);
    const legacyHeat = requireDefined(
      requireDefined(requireDefined(legacyParsed.finals[0]).standings[0]).heatResults[0],
    );
    expect(legacyHeat.dq).toBe(false);
    expect(legacyHeat.adjustmentNote).toBeNull();

    const normalizedDq = requireDefined(
      parseEventResult(
        normalizeEventResult(
          makeResultWithHeat({ dq: true, adjustmentNote: 'Jump start' }),
        ),
      ) ?? undefined,
    );
    const dqHeat = requireDefined(
      requireDefined(requireDefined(normalizedDq.finals[0]).standings[0]).heatResults[0],
    );
    expect(dqHeat.dq).toBe(true);
    expect(dqHeat.adjustmentNote).toBe('Jump start');

    expect(parseEventResult(makeResultWithHeat({ dq: 'yes' }))).toBeNull();
    expect(parseEventResult(makeResultWithHeat({ adjustmentNote: 42 }))).toBeNull();
  });
});

describe('FirebaseCupAdapter & StaticCupAdapter', () => {
  it('streams /cups.json SSE put, patch, null deletions, and sorts cups deterministically', () => {
    const created: FakeEventSource[] = [];
    const urls: string[] = [];
    const adapter = new FirebaseCupAdapter({
      rtdbUrl: 'http://127.0.0.1:9005?ns=demo-velocidrone-sim-cup-default-rtdb',
      createEventSource: (url) => {
        urls.push(url);
        const source = new FakeEventSource();
        created.push(source);
        return source;
      },
    });

    const emissions: Array<readonly LoadedCupDataset[]> = [];
    const connections: boolean[] = [];

    const unsubscribe = adapter.subscribe({
      onDatasets: (datasets) => emissions.push(datasets),
      onConnectionChange: (connected) => connections.push(connected),
    });

    expect(urls).toEqual([
      'http://127.0.0.1:9005/cups.json?ns=demo-velocidrone-sim-cup-default-rtdb',
    ]);

    const source = requireDefined(created[0]);
    source.emit('open', new Event('open'));
    expect(connections).toEqual([true]);

    source.emit(
      'put',
      new MessageEvent('put', {
        data: JSON.stringify({
          path: '/',
          data: {
            '2026-winter': {
              config: SAMPLE_CUP_CONFIG,
              races: {
                '01-opener': {
                  schemaVersion: 1,
                  event: SAMPLE_EVENT_RESULT.event,
                  completedAt: SAMPLE_EVENT_RESULT.completedAt,
                  overallStandings: SAMPLE_EVENT_RESULT.overallStandings,
                },
              },
            },
            '2025-autumn': {
              config: { ...SAMPLE_CUP_CONFIG, cupId: '2025-autumn', title: '2025 Autumn Cup' },
            },
            'broken-cup': {
              config: { cupId: 'broken-cup' },
            },
          },
        }),
      }),
    );

    const firstSnap = requireDefined(emissions[0]);
    expect(firstSnap.map((d) => d.cupId)).toEqual(['2025-autumn', '2026-winter']);
    expect(firstSnap[0]?.summary.races).toEqual([]);
    expect(firstSnap[1]?.summary.standings[0]?.countedPoints).toBe(26);

    source.emit(
      'patch',
      new MessageEvent('patch', {
        data: JSON.stringify({
          path: '/2026-winter/config',
          data: { title: '2026 Winter Cup (Updated)' },
        }),
      }),
    );
    const afterConfigPatch = requireDefined(emissions[1]);
    expect(afterConfigPatch[1]?.summary.config.title).toBe('2026 Winter Cup (Updated)');
    expect(afterConfigPatch[1]?.summary.config.pointsByOverallRank).toEqual([25, 20, 16]);

    source.emit(
      'put',
      new MessageEvent('put', {
        data: JSON.stringify({
          path: '/2026-winter/races/02-round',
          data: {
            ...SAMPLE_EVENT_RESULT,
            event: { ...SAMPLE_EVENT_RESULT.event, eventId: '02-round', title: 'Round 2' },
            completedAt: SAMPLE_EVENT_RESULT.completedAt + 1000,
          },
        }),
      }),
    );
    expect(requireDefined(emissions[2])[1]?.summary.races).toHaveLength(2);

    source.emit(
      'patch',
      new MessageEvent('patch', {
        data: JSON.stringify({
          path: '/2026-winter/races',
          data: { '01-opener': null },
        }),
      }),
    );
    const afterRaceDeletePatch = requireDefined(emissions[3]);
    expect(afterRaceDeletePatch[1]?.summary.races.map((r) => r.raceSlug)).toEqual(['02-round']);

    source.emit(
      'put',
      new MessageEvent('put', {
        data: JSON.stringify({
          path: '/2025-autumn',
          data: null,
        }),
      }),
    );
    expect(requireDefined(emissions[4]).map((d) => d.cupId)).toEqual(['2026-winter']);

    source.emit('error', new Event('error'));
    expect(connections).toEqual([true, false]);

    unsubscribe();
    expect(source.closed).toBe(true);
  });

  it('emits static datasets synchronously via StaticCupAdapter', () => {
    const staticDataset: LoadedCupDataset = {
      cupId: 'static-cup',
      summary: {
        config: SAMPLE_CUP_CONFIG,
        races: [],
        standings: [],
      },
    };
    const adapter = new StaticCupAdapter([staticDataset]);
    const emissions: Array<readonly LoadedCupDataset[]> = [];
    const connections: boolean[] = [];

    const unsub = adapter.subscribe({
      onDatasets: (datasets) => emissions.push(datasets),
      onConnectionChange: (connected) => connections.push(connected),
    });
    unsub();

    expect(connections).toEqual([true]);
    expect(emissions).toEqual([[staticDataset]]);
  });

  it('re-exports applyRtdbTreeEvent and reconnects /cups.json stream on stall', () => {
    vi.useFakeTimers();
    try {
      const merged = applyRtdbTreeEvent({ a: { x: 1, y: 2 } }, '/a', { y: 3 }, false);
      expect(merged).toEqual({ a: { x: 1, y: 3 } });

      const created: FakeEventSource[] = [];
      const clock = new FakeClock(unixMicros(1_000_000));
      const adapter = new FirebaseCupAdapter({
        rtdbUrl: 'https://demo.firebaseio.com',
        clock,
        stallTimeoutMs: 45_000,
        baseRetryMs: 1_000,
        windowTarget: null,
        documentTarget: null,
        createEventSource: () => {
          const source = new FakeEventSource();
          created.push(source);
          return source;
        },
      });
      const connections: boolean[] = [];
      const unsubscribe = adapter.subscribe({
        onDatasets: () => undefined,
        onConnectionChange: (connected) => connections.push(connected),
      });

      requireDefined(created[0]).emit('open', new Event('open'));
      clock.advanceMs(45_000);
      vi.advanceTimersByTime(45_000);
      expect(requireDefined(created[0]).closed).toBe(true);
      expect(connections).toEqual([true, false]);

      vi.advanceTimersByTime(1_000);
      expect(created).toHaveLength(2);
      requireDefined(created[1]).emit('open', new Event('open'));
      expect(connections).toEqual([true, false, true]);

      unsubscribe();
      expect(requireDefined(created[1]).closed).toBe(true);
    } finally {
      vi.useRealTimers();
    }
  });
});

describe('rtdbSseStream resilience', () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it('computes capped exponential reconnect delays (1s -> 2s -> 4s -> 8s -> 15s)', () => {
    expect(DEFAULT_SSE_STALL_TIMEOUT_MS).toBe(45_000);
    expect(DEFAULT_SSE_BASE_RETRY_MS).toBe(1_000);
    expect(DEFAULT_SSE_MAX_RETRY_MS).toBe(15_000);

    expect(computeSseReconnectDelayMs(0)).toBe(1_000);
    expect(computeSseReconnectDelayMs(1)).toBe(2_000);
    expect(computeSseReconnectDelayMs(2)).toBe(4_000);
    expect(computeSseReconnectDelayMs(3)).toBe(8_000);
    expect(computeSseReconnectDelayMs(4)).toBe(15_000);
    expect(computeSseReconnectDelayMs(10)).toBe(15_000);
    expect(computeSseReconnectDelayMs(-3)).toBe(1_000);
    expect(computeSseReconnectDelayMs(Number.NaN)).toBe(1_000);
    expect(computeSseReconnectDelayMs(2, 500, 1_200)).toBe(1_200);
  });

  it('resets stall watchdog on keep-alive and reconnects when stalled', () => {
    vi.useFakeTimers();
    const created: FakeEventSource[] = [];
    const clock = new FakeClock(unixMicros(1_000_000));
    const connections: boolean[] = [];

    const unsubscribe = subscribeRtdbSseStream({
      url: 'https://demo.firebaseio.com/live.json',
      clock,
      windowTarget: null,
      documentTarget: null,
      createEventSource: () => {
        const source = new FakeEventSource();
        created.push(source);
        return source;
      },
      onData: () => undefined,
      onConnectionChange: (connected) => connections.push(connected),
    });

    const first = requireDefined(created[0]);
    first.emit('open', new Event('open'));

    clock.advanceMs(30_000);
    vi.advanceTimersByTime(30_000);
    first.emit('keep-alive', new MessageEvent('keep-alive', { data: 'null' }));

    clock.advanceMs(30_000);
    vi.advanceTimersByTime(30_000);
    expect(first.closed).toBe(false);
    expect(created).toHaveLength(1);

    clock.advanceMs(15_000);
    vi.advanceTimersByTime(15_000);
    expect(first.closed).toBe(true);
    expect(connections).toEqual([true, false]);

    vi.advanceTimersByTime(1_000);
    expect(created).toHaveLength(2);
    unsubscribe();
  });

  it('reconnects with capped backoff on error, cancel, and auth_revoked and resets on open', () => {
    vi.useFakeTimers();
    const created: FakeEventSource[] = [];
    const clock = new FakeClock(unixMicros(1_000_000));
    const connections: boolean[] = [];

    const unsubscribe = subscribeRtdbSseStream({
      url: 'https://demo.firebaseio.com/live.json',
      clock,
      windowTarget: null,
      documentTarget: null,
      createEventSource: () => {
        const source = new FakeEventSource();
        created.push(source);
        return source;
      },
      onData: () => undefined,
      onConnectionChange: (connected) => connections.push(connected),
    });

    requireDefined(created[0]).emit('error', new Event('error'));
    vi.advanceTimersByTime(999);
    expect(created).toHaveLength(1);
    vi.advanceTimersByTime(1);
    expect(created).toHaveLength(2);

    requireDefined(created[1]).emit('cancel', new Event('cancel'));
    vi.advanceTimersByTime(1_999);
    expect(created).toHaveLength(2);
    vi.advanceTimersByTime(1);
    expect(created).toHaveLength(3);

    requireDefined(created[2]).emit('auth_revoked', new Event('auth_revoked'));
    vi.advanceTimersByTime(3_999);
    expect(created).toHaveLength(3);
    vi.advanceTimersByTime(1);
    expect(created).toHaveLength(4);

    // Opening resets attempt back to 0 so the next error retries after 1s.
    requireDefined(created[3]).emit('open', new Event('open'));
    requireDefined(created[3]).emit('error', new Event('error'));
    vi.advanceTimersByTime(999);
    expect(created).toHaveLength(4);
    vi.advanceTimersByTime(1);
    expect(created).toHaveLength(5);

    expect(connections).toEqual([false, false, false, true, false]);
    unsubscribe();
  });

  it('ignores late events emitted by stale closed EventSource instances', () => {
    vi.useFakeTimers();
    const created: FakeEventSource[] = [];
    const clock = new FakeClock(unixMicros(1_000_000));
    const payloads: Array<{ readonly path: string; readonly data: unknown }> = [];
    const connections: boolean[] = [];

    const unsubscribe = subscribeRtdbSseStream({
      url: 'https://demo.firebaseio.com/live.json',
      clock,
      windowTarget: null,
      documentTarget: null,
      createEventSource: () => {
        const source = new FakeEventSource();
        created.push(source);
        return source;
      },
      onData: (path, data) => payloads.push({ path, data }),
      onConnectionChange: (connected) => connections.push(connected),
    });

    const stale = requireDefined(created[0]);
    stale.emit('error', new Event('error'));
    vi.advanceTimersByTime(1_000);

    const active = requireDefined(created[1]);
    active.emit('open', new Event('open'));

    // Late events from stale instance must be ignored completely.
    stale.emit('open', new Event('open'));
    stale.emit('put', new MessageEvent('put', { data: JSON.stringify({ path: '/stale', data: 1 }) }));
    stale.emit('error', new Event('error'));

    expect(active.closed).toBe(false);
    expect(created).toHaveLength(2);
    expect(payloads).toEqual([]);
    expect(connections).toEqual([false, true]);

    unsubscribe();
  });

  it('reconnects immediately on online and visible-after-stall wake-up and cleans up idempotently', () => {
    vi.useFakeTimers();
    const created: FakeEventSource[] = [];
    const clock = new FakeClock(unixMicros(1_000_000));
    const win = new FakeWakeTarget();
    const doc = new FakeDocumentTarget();
    const connections: boolean[] = [];

    const unsubscribe = subscribeRtdbSseStream({
      url: 'https://demo.firebaseio.com/live.json',
      clock,
      stallTimeoutMs: 45_000,
      windowTarget: win,
      documentTarget: doc,
      createEventSource: () => {
        const source = new FakeEventSource();
        created.push(source);
        return source;
      },
      onData: () => undefined,
      onConnectionChange: (connected) => connections.push(connected),
    });

    expect(win.listenerCount('online')).toBe(1);
    expect(doc.listenerCount('visibilitychange')).toBe(1);

    requireDefined(created[0]).emit('open', new Event('open'));
    expect(connections).toEqual([true]);

    // Healthy visible tab switch should not force reconnect.
    doc.visibilityState = 'hidden';
    doc.trigger('visibilitychange');
    clock.advanceMs(5_000);
    doc.visibilityState = 'visible';
    doc.trigger('visibilitychange');
    expect(created).toHaveLength(1);
    expect(connections).toEqual([true]);

    // Returning to visible after a stall gap emits disconnect and reconnects immediately.
    clock.advanceMs(46_000);
    doc.trigger('visibilitychange');
    expect(requireDefined(created[0]).closed).toBe(true);
    expect(created).toHaveLength(2);
    expect(connections).toEqual([true, false]);

    requireDefined(created[1]).emit('open', new Event('open'));
    expect(connections).toEqual([true, false, true]);

    // Returning to visible when EventSource is CLOSED (readyState === 2) forces immediate reconnect.
    requireDefined(created[1]).readyState = 2;
    doc.trigger('visibilitychange');
    expect(requireDefined(created[1]).closed).toBe(true);
    expect(created).toHaveLength(3);
    expect(connections).toEqual([true, false, true, false]);

    // Going online cancels pending backoff retry and connects immediately without duplicate false.
    requireDefined(created[2]).emit('error', new Event('error'));
    win.trigger('online');
    expect(created).toHaveLength(4);
    expect(connections).toEqual([true, false, true, false, false]);

    unsubscribe();
    unsubscribe();
    expect(requireDefined(created[3]).closed).toBe(true);
    expect(win.listenerCount('online')).toBe(0);
    expect(doc.listenerCount('visibilitychange')).toBe(0);

    win.trigger('online');
    doc.trigger('visibilitychange');
    vi.advanceTimersByTime(60_000);
    expect(created).toHaveLength(4);
  });

  it('does not treat visibilitychange as stalled when stallTimeoutMs is 0 or negative', () => {
    vi.useFakeTimers();
    const created: FakeEventSource[] = [];
    const clock = new FakeClock(unixMicros(1_000_000));
    const doc = new FakeDocumentTarget();

    const unsubscribe = subscribeRtdbSseStream({
      url: 'https://demo.firebaseio.com/live.json',
      clock,
      stallTimeoutMs: 0,
      windowTarget: null,
      documentTarget: doc,
      createEventSource: () => {
        const source = new FakeEventSource();
        created.push(source);
        return source;
      },
      onData: () => undefined,
      onConnectionChange: () => undefined,
    });

    requireDefined(created[0]).emit('open', new Event('open'));
    clock.advanceMs(120_000);
    doc.visibilityState = 'visible';
    doc.trigger('visibilitychange');
    expect(created).toHaveLength(1);
    expect(requireDefined(created[0]).closed).toBe(false);

    unsubscribe();
  });
});

describe('FirebaseRtdbAdapter incremental tree merging', () => {
  it('classifies affected /live subtrees accurately', () => {
    expect(affectedLiveSubtrees('/')).toEqual(['meta', 'standings_and_bracket', 'active_heat']);
    expect(affectedLiveSubtrees('/meta')).toEqual(['meta']);
    expect(affectedLiveSubtrees('/meta/updatedAt')).toEqual(['meta']);
    expect(affectedLiveSubtrees('/standings_and_bracket/finals/0')).toEqual([
      'standings_and_bracket',
    ]);
    expect(affectedLiveSubtrees('/active_heat/pilots/0/gate')).toEqual(['active_heat']);
    expect(affectedLiveSubtrees('/other')).toEqual([]);
  });

  it('merges nested /meta/updatedAt and /active_heat/pilots patches without dropping siblings', () => {
    const created: FakeEventSource[] = [];
    const adapter = new FirebaseRtdbAdapter({
      rtdbUrl: 'https://demo.firebaseio.com',
      windowTarget: null,
      documentTarget: null,
      createEventSource: () => {
        const source = new FakeEventSource();
        created.push(source);
        return source;
      },
    });

    const metas: Array<LiveEventMeta | null> = [];
    const brackets: LiveBracketState[] = [];
    const heats: Array<LiveActiveHeat | null> = [];
    adapter.subscribe({
      onMeta: (m) => metas.push(m),
      onBracket: (b) => brackets.push(b),
      onActiveHeat: (h) => heats.push(h),
      onConnectionChange: () => undefined,
    });

    const source = requireDefined(created[0]);
    source.emit(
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

    source.emit(
      'put',
      new MessageEvent('put', {
        data: JSON.stringify({
          path: '/meta/updatedAt',
          data: SAMPLE_META.updatedAt + 5_000_000,
        }),
      }),
    );
    expect(metas).toHaveLength(2);
    expect(metas[1]).toEqual({ ...SAMPLE_META, updatedAt: SAMPLE_META.updatedAt + 5_000_000 });
    expect(brackets).toHaveLength(1);
    expect(heats).toHaveLength(1);

    source.emit(
      'patch',
      new MessageEvent('patch', {
        data: JSON.stringify({
          path: '/active_heat/pilots',
          data: {
            '0': { ...requireDefined(SAMPLE_HEAT.pilots[0]), gate: 9, timeMs: 35_000 },
          },
        }),
      }),
    );
    expect(heats).toHaveLength(2);
    expect(requireDefined(heats[1]?.pilots[0]).gate).toBe(9);
    expect(requireDefined(heats[1]?.pilots[0]).pilotName).toBe('VortexFPV');

    source.emit(
      'put',
      new MessageEvent('put', {
        data: JSON.stringify({
          path: '/active_heat/pilots/0/gate',
          data: 10,
        }),
      }),
    );
    expect(heats).toHaveLength(3);
    expect(requireDefined(heats[2]?.pilots[0]).gate).toBe(10);

    source.emit(
      'put',
      new MessageEvent('put', {
        data: JSON.stringify({ path: '/active_heat', data: null }),
      }),
    );
    expect(heats[3]).toBeNull();
  });

  it('replaces the local /live tree cleanly across stall reconnects and clears deleted subtrees', () => {
    vi.useFakeTimers();
    try {
      const created: FakeEventSource[] = [];
      const clock = new FakeClock(unixMicros(1_000_000));
      const adapter = new FirebaseRtdbAdapter({
        rtdbUrl: 'https://demo.firebaseio.com',
        clock,
        stallTimeoutMs: 45_000,
        baseRetryMs: 1_000,
        windowTarget: null,
        documentTarget: null,
        createEventSource: () => {
          const source = new FakeEventSource();
          created.push(source);
          return source;
        },
      });

      const metas: Array<LiveEventMeta | null> = [];
      const heats: Array<LiveActiveHeat | null> = [];
      const connections: boolean[] = [];
      const unsubscribe = adapter.subscribe({
        onMeta: (m) => metas.push(m),
        onBracket: () => undefined,
        onActiveHeat: (h) => heats.push(h),
        onConnectionChange: (c) => connections.push(c),
      });

      const first = requireDefined(created[0]);
      first.emit('open', new Event('open'));
      first.emit(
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
      expect(metas).toHaveLength(1);
      expect(heats).toEqual([SAMPLE_HEAT]);

      // Stall triggers disconnect + retry; opening the new stream must not emit stale data before put.
      clock.advanceMs(45_000);
      vi.advanceTimersByTime(45_000);
      vi.advanceTimersByTime(1_000);
      const second = requireDefined(created[1]);
      second.emit('open', new Event('open'));
      expect(connections).toEqual([true, false, true]);
      expect(metas).toHaveLength(1);
      expect(heats).toHaveLength(1);

      // Reconnect root put omits active_heat (deleted while disconnected) -> clears activeHeat.
      const updatedMeta: LiveEventMeta = { ...SAMPLE_META, updatedAt: SAMPLE_META.updatedAt + 10_000 };
      second.emit(
        'put',
        new MessageEvent('put', {
          data: JSON.stringify({
            path: '/',
            data: {
              meta: updatedMeta,
              standings_and_bracket: SAMPLE_BRACKET,
            },
          }),
        }),
      );
      expect(metas).toEqual([SAMPLE_META, updatedMeta]);
      expect(heats).toEqual([SAMPLE_HEAT, null]);

      unsubscribe();
    } finally {
      vi.useRealTimers();
    }
  });

  it('preserves prototype-named keys when applying patches via Object.hasOwn', () => {
    const merged = applyRtdbTreeEvent(
      { constructor: 'keep-me', toString: 'keep-str', normal: 1 },
      '/',
      { normal: 2 },
      false,
    );
    expect(merged.normal).toBe(2);
    expect(merged.constructor).toBe('keep-me');
    expect(merged.toString).toBe('keep-str');
  });
});
