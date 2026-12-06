import { afterEach, describe, expect, it, vi } from 'vitest';
import { FakeRaceFeedAdapter } from '../src/adapters/fakeAdapter';
import { FirebaseRtdbAdapter, type EventSourceLike } from '../src/adapters/firebaseRtdbAdapter';
import { LocalWebSocketAdapter, type WebSocketLike } from '../src/adapters/localWsAdapter';
import { parseLiveFeedMessage } from '../src/adapters/parsers';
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
