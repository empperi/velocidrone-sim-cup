import { describe, expect, it } from 'vitest';
import { FirebaseRtdbAdapter } from '../src/adapters/firebaseRtdbAdapter';
import { LocalWebSocketAdapter } from '../src/adapters/localWsAdapter';
import type { LiveActiveHeat } from '../src/generated/LiveActiveHeat';
import type { LiveBracketState } from '../src/generated/LiveBracketState';
import type { LiveEventMeta } from '../src/generated/LiveEventMeta';
import {
  DEMO_ACTIVE_HEAT,
  DEMO_BRACKET_STATE,
  DEMO_COUNTDOWN_HEAT,
  DEMO_EVENT_META,
  DEMO_TT_META,
} from '../src/overlay/overlayDemoData';
import {
  DemoOverlayAdapter,
  parseOverlayOptions,
  resolveOverlayMode,
  resolveOverlayTransport,
  selectOverlayAdapter,
} from '../src/overlay/overlayHelpers';

function makeMeta(phase: LiveEventMeta['phase'], active = true): LiveEventMeta {
  return {
    ...DEMO_EVENT_META,
    phase,
    active,
  };
}

function makeIdleHeat(phase: LiveActiveHeat['phase']): LiveActiveHeat {
  return {
    finalIndex: phase === 'timeTrials' ? null : 1,
    heatNumber: 1,
    phase,
    countdown: null,
    raceActive: false,
    pilots: [],
    updatedAt: 1_700_000_000_000_000,
  };
}

describe('parseOverlayOptions', () => {
  it('returns default layout options when search is empty or invalid', () => {
    expect(parseOverlayOptions('')).toEqual({
      scene: 'auto',
      anchor: 'left',
      scale: 1,
      checkerBg: false,
      demo: false,
    });

    expect(parseOverlayOptions('?scene=unknown&anchor=center&scale=abc&bg=solid&demo=0')).toEqual({
      scene: 'auto',
      anchor: 'left',
      scale: 1,
      checkerBg: false,
      demo: false,
    });
  });

  it('parses valid scene, anchor, bg=checker, demo presets, and clamps scale to 0.5..2.0', () => {
    expect(parseOverlayOptions('?scene=bracket&anchor=right&scale=1.25&bg=checker&demo=1')).toEqual({
      scene: 'bracket',
      anchor: 'right',
      scale: 1.25,
      checkerBg: true,
      demo: 'heat',
    });

    expect(parseOverlayOptions('?scene=tt&scale=0.1&demo=true')).toEqual({
      scene: 'tt',
      anchor: 'left',
      scale: 0.5,
      checkerBg: false,
      demo: 'heat',
    });

    expect(parseOverlayOptions('?demo=countdown')).toEqual({
      scene: 'auto',
      anchor: 'left',
      scale: 1,
      checkerBg: false,
      demo: 'countdown',
    });
    expect(parseOverlayOptions('?demo=tt').demo).toBe('tt');
    expect(parseOverlayOptions('?demo=finals').demo).toBe('finals');
    expect(parseOverlayOptions('?demo=heat').demo).toBe('heat');

    expect(parseOverlayOptions('?scene=hud&scale=4.5')).toEqual({
      scene: 'hud',
      anchor: 'left',
      scale: 2,
      checkerBg: false,
      demo: false,
    });
  });
});

describe('resolveOverlayMode', () => {
  const defaultOpts = parseOverlayOptions('');
  const emptyBracket: LiveBracketState = {
    timeTrials: [],
    finals: [],
    updatedAt: 1_700_000_000_000_000,
  };

  it('returns hidden when offline or connecting unless demo mode is active', () => {
    expect(
      resolveOverlayMode(defaultOpts, 'offline', DEMO_EVENT_META, DEMO_BRACKET_STATE, DEMO_ACTIVE_HEAT),
    ).toBe('hidden');
    expect(
      resolveOverlayMode(defaultOpts, 'connecting', DEMO_EVENT_META, DEMO_BRACKET_STATE, DEMO_ACTIVE_HEAT),
    ).toBe('hidden');

    expect(
      resolveOverlayMode(parseOverlayOptions('?demo=1'), 'offline', DEMO_EVENT_META, DEMO_BRACKET_STATE, DEMO_ACTIVE_HEAT),
    ).toBe('heat-tower');
    expect(
      resolveOverlayMode(parseOverlayOptions('?demo=countdown'), 'offline', DEMO_EVENT_META, DEMO_BRACKET_STATE, DEMO_COUNTDOWN_HEAT),
    ).toBe('countdown');
    expect(
      resolveOverlayMode(parseOverlayOptions('?demo=tt'), 'offline', DEMO_TT_META, DEMO_BRACKET_STATE, null),
    ).toBe('tt-card');
    expect(
      resolveOverlayMode(parseOverlayOptions('?demo=finals'), 'offline', DEMO_EVENT_META, DEMO_BRACKET_STATE, null),
    ).toBe('bracket-full');
  });

  it('respects explicit ?scene=bracket and ?scene=tt overrides', () => {
    const bracketOpts = parseOverlayOptions('?scene=bracket');
    expect(
      resolveOverlayMode(bracketOpts, 'live', DEMO_EVENT_META, DEMO_BRACKET_STATE, DEMO_ACTIVE_HEAT),
    ).toBe('bracket-full');
    expect(
      resolveOverlayMode(bracketOpts, 'live', DEMO_EVENT_META, emptyBracket, DEMO_ACTIVE_HEAT),
    ).toBe('hidden');

    const ttOpts = parseOverlayOptions('?scene=tt');
    expect(
      resolveOverlayMode(ttOpts, 'live', DEMO_EVENT_META, DEMO_BRACKET_STATE, DEMO_ACTIVE_HEAT),
    ).toBe('tt-card');
    expect(
      resolveOverlayMode(ttOpts, 'live', DEMO_EVENT_META, emptyBracket, DEMO_ACTIVE_HEAT),
    ).toBe('hidden');
  });

  it('auto-switches across countdown, heat-tower, bracket-full, tt-card, and hidden in lobbySetup', () => {
    const hudOpts = parseOverlayOptions('?scene=hud');

    expect(
      resolveOverlayMode(defaultOpts, 'live', DEMO_EVENT_META, DEMO_BRACKET_STATE, DEMO_ACTIVE_HEAT),
    ).toBe('heat-tower');
    expect(
      resolveOverlayMode(
        defaultOpts,
        'live',
        makeMeta('finalsRunning'),
        DEMO_BRACKET_STATE,
        { ...makeIdleHeat('finalsRunning'), countdown: 3 },
      ),
    ).toBe('countdown');
    expect(
      resolveOverlayMode(
        hudOpts,
        'live',
        makeMeta('timeTrials'),
        DEMO_BRACKET_STATE,
        { ...makeIdleHeat('timeTrials'), countdown: 3 },
      ),
    ).toBe('countdown');
    expect(
      resolveOverlayMode(
        hudOpts,
        'live',
        makeMeta('timeTrials'),
        DEMO_BRACKET_STATE,
        { ...makeIdleHeat('timeTrials'), countdown: 0, raceActive: true },
      ),
    ).toBe('heat-tower');
    expect(
      resolveOverlayMode(
        hudOpts,
        'live',
        makeMeta('finalsRunning'),
        DEMO_BRACKET_STATE,
        makeIdleHeat('finalsRunning'),
      ),
    ).toBe('hidden');

    expect(
      resolveOverlayMode(
        defaultOpts,
        'live',
        makeMeta('bracketPreview'),
        DEMO_BRACKET_STATE,
        makeIdleHeat('bracketPreview'),
      ),
    ).toBe('bracket-full');
    expect(
      resolveOverlayMode(
        defaultOpts,
        'live',
        makeMeta('finalsRunning'),
        DEMO_BRACKET_STATE,
        null,
      ),
    ).toBe('bracket-full');
    expect(
      resolveOverlayMode(
        defaultOpts,
        'live',
        makeMeta('eventCompleted'),
        DEMO_BRACKET_STATE,
        null,
      ),
    ).toBe('bracket-full');
    expect(
      resolveOverlayMode(
        defaultOpts,
        'live',
        makeMeta('finalsRunning'),
        emptyBracket,
        null,
      ),
    ).toBe('hidden');

    expect(
      resolveOverlayMode(
        defaultOpts,
        'live',
        makeMeta('timeTrials'),
        DEMO_BRACKET_STATE,
        makeIdleHeat('timeTrials'),
      ),
    ).toBe('tt-card');
    expect(
      resolveOverlayMode(
        defaultOpts,
        'live',
        makeMeta('timeTrials'),
        emptyBracket,
        null,
      ),
    ).toBe('hidden');

    expect(
      resolveOverlayMode(
        defaultOpts,
        'live',
        makeMeta('lobbySetup'),
        DEMO_BRACKET_STATE,
        null,
      ),
    ).toBe('hidden');
  });
});

describe('DemoOverlayAdapter & selectOverlayAdapter', () => {
  it('has deterministic demo data with 6 TT pilots and A-Final / B-Final bracket', () => {
    expect(DEMO_BRACKET_STATE.timeTrials).toHaveLength(6);
    expect(DEMO_BRACKET_STATE.finals.map((f) => f.label)).toEqual(['A-Final', 'B-Final']);
    expect(DEMO_ACTIVE_HEAT.pilots.length).toBeGreaterThan(0);
    expect(DEMO_EVENT_META.active).toBe(true);
  });

  it('emits demo meta, bracket, activeHeat, and connection immediately across demo presets', () => {
    const heatAdapter = new DemoOverlayAdapter();
    const metas: LiveEventMeta[] = [];
    const brackets: LiveBracketState[] = [];
    const heats: Array<LiveActiveHeat | null> = [];
    const connections: boolean[] = [];

    const unsub = heatAdapter.subscribe({
      onMeta: (m) => metas.push(m),
      onBracket: (b) => brackets.push(b),
      onActiveHeat: (h) => heats.push(h),
      onConnectionChange: (c) => connections.push(c),
    });
    unsub();

    expect(connections).toEqual([true]);
    expect(metas).toEqual([DEMO_EVENT_META]);
    expect(brackets).toEqual([DEMO_BRACKET_STATE]);
    expect(heats).toEqual([DEMO_ACTIVE_HEAT]);

    const countdownHeats: Array<LiveActiveHeat | null> = [];
    new DemoOverlayAdapter('countdown').subscribe({
      onMeta: () => undefined,
      onBracket: () => undefined,
      onActiveHeat: (h) => countdownHeats.push(h),
      onConnectionChange: () => undefined,
    });
    expect(countdownHeats).toEqual([DEMO_COUNTDOWN_HEAT]);

    const ttMetas: LiveEventMeta[] = [];
    const ttHeats: Array<LiveActiveHeat | null> = [];
    new DemoOverlayAdapter('tt').subscribe({
      onMeta: (m) => ttMetas.push(m),
      onBracket: () => undefined,
      onActiveHeat: (h) => ttHeats.push(h),
      onConnectionChange: () => undefined,
    });
    expect(ttMetas).toEqual([DEMO_TT_META]);
    expect(ttHeats).toEqual([null]);

    const finalsHeats: Array<LiveActiveHeat | null> = [];
    new DemoOverlayAdapter('finals').subscribe({
      onMeta: () => undefined,
      onBracket: () => undefined,
      onActiveHeat: (h) => finalsHeats.push(h),
      onConnectionChange: () => undefined,
    });
    expect(finalsHeats).toEqual([null]);
  });

  it('selects Demo, explicit ?ws, ?source=local, ?rtdb/envRtdbUrl, or host-matched WebSocket', () => {
    const vdLocation = { host: '127.0.0.1:9000', hostname: '127.0.0.1', protocol: 'http:' };
    const httpsLocation = { host: 'cup.example.com', hostname: 'cup.example.com', protocol: 'https:' };

    expect(selectOverlayAdapter('?demo=1', vdLocation)).toBeInstanceOf(DemoOverlayAdapter);
    expect(resolveOverlayTransport('?demo=true', vdLocation)).toEqual({ kind: 'demo', mode: 'heat' });
    expect(resolveOverlayTransport('?demo=countdown', vdLocation)).toEqual({ kind: 'demo', mode: 'countdown' });

    expect(resolveOverlayTransport('?ws=ws://127.0.0.1:9100/ws', vdLocation, 'https://ignored.firebaseio.com')).toEqual({
      kind: 'ws',
      url: 'ws://127.0.0.1:9100/ws',
    });
    expect(selectOverlayAdapter('?ws=ws://127.0.0.1:9100/ws', vdLocation)).toBeInstanceOf(
      LocalWebSocketAdapter,
    );

    expect(resolveOverlayTransport('?source=local', httpsLocation, 'https://ignored.firebaseio.com')).toEqual({
      kind: 'ws',
      url: 'ws://cup.example.com:9000/ws',
    });
    expect(resolveOverlayTransport('?source=local', { host: '', hostname: '', protocol: 'http:' })).toEqual({
      kind: 'ws',
      url: 'ws://127.0.0.1:9000/ws',
    });

    expect(resolveOverlayTransport('?rtdb=https://custom.firebaseio.com', vdLocation)).toEqual({
      kind: 'rtdb',
      rtdbUrl: 'https://custom.firebaseio.com',
    });
    expect(selectOverlayAdapter('?rtdb=https://custom.firebaseio.com', vdLocation)).toBeInstanceOf(
      FirebaseRtdbAdapter,
    );

    expect(resolveOverlayTransport('', httpsLocation, 'https://env-cup.firebaseio.com')).toEqual({
      kind: 'rtdb',
      rtdbUrl: 'https://env-cup.firebaseio.com',
    });

    expect(resolveOverlayTransport('', vdLocation)).toEqual({
      kind: 'ws',
      url: 'ws://127.0.0.1:9000/ws',
    });
    expect(resolveOverlayTransport('', httpsLocation)).toEqual({
      kind: 'ws',
      url: 'wss://cup.example.com/ws',
    });
    expect(selectOverlayAdapter('', vdLocation)).toBeInstanceOf(LocalWebSocketAdapter);
  });
});
