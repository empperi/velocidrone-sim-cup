import { mount } from '@vue/test-utils';
import { createMemoryHistory, createRouter } from 'vue-router';
import { afterEach, describe, expect, it, vi } from 'vitest';
import App from '../src/App.vue';
import OverlayBracketCard from '../src/components/overlay/OverlayBracketCard.vue';
import OverlayStagingCard from '../src/components/overlay/OverlayStagingCard.vue';
import { FakeRaceFeedAdapter } from '../src/adapters/fakeAdapter';
import { FakeClock, unixMicros } from '../src/clock';
import type { LiveActiveHeat } from '../src/generated/LiveActiveHeat';
import type { LiveBracketState } from '../src/generated/LiveBracketState';
import type { LiveEventMeta } from '../src/generated/LiveEventMeta';
import {
  DEMO_BRACKET_STATE,
  DEMO_COMPLETED_BRACKET_STATE,
  DEMO_EVENT_META,
} from '../src/overlay/overlayDemoData';
import { createAppRouter } from '../src/router';
import OverlayView from '../src/views/OverlayView.vue';

function makeMeta(phase: LiveEventMeta['phase'], active = true): LiveEventMeta {
  return {
    ...DEMO_EVENT_META,
    phase,
    active,
  };
}

function makeBracketWithTenTt(): LiveBracketState {
  const entries = Array.from({ length: 12 }, (_, idx) => ({
    rank: idx + 1,
    pilotName: `Pilot-${idx + 1}`,
    uid: 2000 + idx,
    metric: { kind: 'threeConsecutive' as const, totalMs: 50_000 + idx * 450 },
    bestLapMs: 16_500 + idx * 140,
    runsCount: 3,
    achievedAt: 100_000 + idx * 1_000,
  }));
  return {
    timeTrials: entries,
    finals: DEMO_BRACKET_STATE.finals,
    updatedAt: 1_700_000_000_000_000,
  };
}

function makeHeat(
  pilots: LiveActiveHeat['pilots'],
  overrides: Partial<LiveActiveHeat> = {},
): LiveActiveHeat {
  return {
    finalIndex: 1,
    heatNumber: 2,
    phase: 'finalsRunning',
    countdown: null,
    raceActive: true,
    pilots,
    updatedAt: 1_700_000_000_000_000,
    ...overrides,
  };
}

afterEach(() => {
  document.documentElement.classList.remove('overlay-mode');
  document.body.classList.remove('overlay-mode');
  window.history.replaceState(null, '', '/');
});

describe('OverlayView', () => {
  it('renders deterministic demo tower with right anchor, scale CSS var, and checkerboard preview', () => {
    const wrapper = mount(OverlayView, {
      props: {
        search: '?demo=1&anchor=right&scale=1.25&bg=checker',
      },
    });

    const stage = wrapper.find('[data-testid="overlay-stage"]');
    expect(stage.exists()).toBe(true);
    expect(stage.classes()).toContain('is-checker-bg');
    expect(stage.classes()).toContain('is-anchor-right');
    expect(stage.attributes('style')).toContain('--overlay-scale: 1.25');

    const tower = wrapper.find('[data-testid="overlay-position-tower"]');
    expect(tower.exists()).toBe(true);
    expect(tower.text()).toContain('Velocidrone Broadcast Cup');
    expect(tower.text()).toContain('B-Final');
    expect(tower.text()).toContain('ZephyrQuad');
    expect(tower.text()).toContain('KestrelRacer');
    expect(tower.text()).toContain('PulseFPV');
    expect(tower.text()).toContain('36.140s');
    expect(tower.text()).toContain('LEADER');
    expect(tower.text()).toContain('+0.412s');
  });

  it('fades to completely hidden/transparent when offline, connecting, or in lobbySetup', async () => {
    const adapter = new FakeRaceFeedAdapter();
    const wrapper = mount(OverlayView, {
      props: { adapter, search: '' },
    });

    expect(wrapper.find('[data-testid="overlay-stage"]').attributes('data-display-mode')).toBe('hidden');
    expect(wrapper.find('[data-testid="overlay-position-tower"]').exists()).toBe(false);
    expect(wrapper.find('[data-testid="overlay-staging-card"]').exists()).toBe(false);
    expect(wrapper.find('[data-testid="overlay-bracket-card"]').exists()).toBe(false);
    expect(wrapper.text().trim()).toBe('');

    adapter.emitConnectionChange(true);
    adapter.emitMeta(makeMeta('lobbySetup', true));
    await wrapper.vm.$nextTick();
    expect(wrapper.find('[data-testid="overlay-stage"]').attributes('data-display-mode')).toBe('hidden');
    expect(wrapper.text().trim()).toBe('');

    adapter.emitMeta(makeMeta('finalsRunning', false));
    await wrapper.vm.$nextTick();
    expect(wrapper.find('[data-testid="overlay-stage"]').attributes('data-display-mode')).toBe('hidden');
    expect(wrapper.text().trim()).toBe('');
  });

  it('displays centered countdown card with expected grid and swaps to green-flag tower at 0', async () => {
    const adapter = new FakeRaceFeedAdapter();
    const clock = new FakeClock(unixMicros(DEMO_EVENT_META.updatedAt));
    const wrapper = mount(OverlayView, {
      props: { adapter, clock, search: '' },
    });

    adapter.emitConnectionChange(true);
    adapter.emitMeta(makeMeta('finalsRunning'));
    adapter.emitBracket(DEMO_BRACKET_STATE);
    adapter.emitActiveHeat(
      makeHeat([], { countdown: 3, raceActive: false }),
    );
    await wrapper.vm.$nextTick();

    expect(wrapper.find('[data-testid="overlay-stage"]').attributes('data-display-mode')).toBe('countdown');
    const countdownCard = wrapper.find('[data-testid="overlay-countdown-card"]');
    expect(countdownCard.exists()).toBe(true);
    expect(countdownCard.find('[data-testid="overlay-countdown"]').text()).toContain('3');
    expect(countdownCard.text()).toContain('ZephyrQuad');
    expect(countdownCard.text()).toContain('KestrelRacer');
    expect(countdownCard.text()).toContain('PulseFPV');

    adapter.emitActiveHeat(
      makeHeat([], { countdown: 0, raceActive: true, updatedAt: 1_700_000_001_000_000 }),
    );
    await wrapper.vm.$nextTick();
    expect(wrapper.find('[data-testid="overlay-stage"]').attributes('data-display-mode')).toBe('heat-tower');
    expect(wrapper.find('[data-testid="overlay-countdown"]').text()).toContain('GO!');
    expect(wrapper.find('[data-testid="overlay-green-flag"]').text()).toContain('GREEN FLAG · RACING');
  });

  it('tracks gate-split gaps, 2.5s gap hold, +1L/FIN status, and +LAP/FINISH! flashes', async () => {
    vi.useFakeTimers();
    try {
      const adapter = new FakeRaceFeedAdapter();
      const clock = new FakeClock(unixMicros(DEMO_EVENT_META.updatedAt));
      const wrapper = mount(OverlayView, {
        props: { adapter, clock, search: '' },
      });

      adapter.emitConnectionChange(true);
      adapter.emitMeta(makeMeta('finalsRunning'));
      adapter.emitBracket(DEMO_BRACKET_STATE);
      adapter.emitActiveHeat(
        makeHeat(
          [
            {
              pilotName: 'ZephyrQuad',
              uid: 1004,
              position: 1,
              lap: 2,
              gate: 5,
              timeMs: 25_000,
              finished: false,
              colour: 'FFA300',
            },
            {
              pilotName: 'KestrelRacer',
              uid: 1005,
              position: 2,
              lap: 2,
              gate: 5,
              timeMs: 25_320,
              finished: false,
              colour: '#00D4FF',
            },
            {
              pilotName: 'PulseFPV',
              uid: 1006,
              position: 3,
              lap: 1,
              gate: 3,
              timeMs: 24_900,
              finished: false,
              colour: '#10b981',
            },
          ],
          { updatedAt: 1_000 },
        ),
      );
      await wrapper.vm.$nextTick();

      const tower = wrapper.find('[data-testid="overlay-position-tower"]');
      expect(tower.text()).toContain('LEADER');
      expect(tower.text()).toContain('+0.320s');
      expect(tower.text()).toContain('+1L');

      const firstColorBar = wrapper.find('.overlay-tower-row');
      expect(firstColorBar.attributes('style')).toContain('--pilot-color: #FFA300');

      // Leader crosses lap, P2 enters unseen gate 7 (raw '--'), gap +0.320s held for 2.5s
      adapter.emitActiveHeat(
        makeHeat(
          [
            {
              pilotName: 'ZephyrQuad',
              uid: 1004,
              position: 1,
              lap: 3,
              gate: 1,
              timeMs: 36_000,
              finished: false,
              colour: 'FFA300',
            },
            {
              pilotName: 'KestrelRacer',
              uid: 1005,
              position: 2,
              lap: 2,
              gate: 7,
              timeMs: 27_100,
              finished: false,
              colour: '#00D4FF',
            },
          ],
          { updatedAt: 2_000 },
        ),
      );
      await wrapper.vm.$nextTick();

      expect(wrapper.find('[data-lap-flash="lap"]').exists()).toBe(true);
      expect(tower.text()).toContain('+LAP');
      expect(tower.text()).toContain('+0.320s');

      vi.advanceTimersByTime(2_600);
      await wrapper.vm.$nextTick();
      expect(tower.text()).not.toContain('+0.320s');

      // Leader finishes
      adapter.emitActiveHeat(
        makeHeat(
          [
            {
              pilotName: 'ZephyrQuad',
              uid: 1004,
              position: 1,
              lap: 3,
              gate: 18,
              timeMs: 53_800,
              finished: true,
              colour: 'FFA300',
            },
          ],
          { updatedAt: 3_000 },
        ),
      );
      await wrapper.vm.$nextTick();
      expect(wrapper.find('[data-lap-flash="finish"]').exists()).toBe(true);
      expect(tower.text()).toContain('FINISH!');
      expect(tower.text()).toContain('FIN');
    } finally {
      vi.useRealTimers();
    }
  });

  it('auto-swaps between centered Finals progression standings, TT Top-10, and demo stage presets', async () => {
    const adapter = new FakeRaceFeedAdapter();
    const clock = new FakeClock(unixMicros(DEMO_EVENT_META.updatedAt + 1_000));
    const wrapper = mount(OverlayView, {
      props: { adapter, clock, search: '' },
    });

    adapter.emitConnectionChange(true);
    adapter.emitMeta(makeMeta('finalsRunning'));
    adapter.emitBracket({
      ...DEMO_BRACKET_STATE,
      finals: [
        DEMO_BRACKET_STATE.finals[0]!,
        {
          ...DEMO_BRACKET_STATE.finals[1]!,
          standings: [
            {
              ...DEMO_BRACKET_STATE.finals[1]!.standings[0]!,
              origin: 'bumpUp',
            },
            DEMO_BRACKET_STATE.finals[1]!.standings[1]!,
            DEMO_BRACKET_STATE.finals[1]!.standings[2]!,
          ],
        },
      ],
    });
    adapter.emitActiveHeat(null);
    await wrapper.vm.$nextTick();

    expect(wrapper.find('[data-testid="overlay-stage"]').attributes('data-display-mode')).toBe('bracket-full');
    const bracket = wrapper.find('[data-testid="overlay-bracket-card"]');
    expect(bracket.exists()).toBe(true);
    expect(bracket.text()).toContain('FINALS & PROGRESSION');
    expect(bracket.text()).toContain('B-Final');
    expect(bracket.text()).toContain('UP NEXT · HEAT 2/2');
    expect(bracket.text()).toContain('PROMOTED');
    expect(bracket.text()).toContain('TT #5');
    expect(bracket.text()).toContain('10 pts');
    expect(bracket.find('.bump-cutline').text()).toContain('Top 1 Advance');

    // Switch to Time Trials phase -> Top 10 compact leaderboard (Pilot-11/12 excluded)
    adapter.emitMeta({ ...makeMeta('timeTrials'), updatedAt: DEMO_EVENT_META.updatedAt + 1_000 });
    adapter.emitBracket({ ...makeBracketWithTenTt(), updatedAt: DEMO_EVENT_META.updatedAt + 1_000 });
    await wrapper.vm.$nextTick();

    expect(wrapper.find('[data-testid="overlay-stage"]').attributes('data-display-mode')).toBe('tt-card');
    const ttCard = wrapper.find('[data-testid="overlay-staging-card"]');
    expect(ttCard.exists()).toBe(true);
    expect(ttCard.text()).toContain('TIME TRIALS');
    expect(ttCard.text()).toContain('Pilot-1');
    expect(ttCard.text()).toContain('Pilot-10');
    expect(ttCard.text()).not.toContain('Pilot-11');

    // Deterministic demo presets
    const countdownDemo = mount(OverlayView, { props: { search: '?demo=countdown' } });
    expect(countdownDemo.find('[data-testid="overlay-countdown-card"]').exists()).toBe(true);
    expect(countdownDemo.find('[data-testid="overlay-countdown"]').text()).toContain('3');

    const ttDemo = mount(OverlayView, { props: { search: '?demo=tt' } });
    expect(ttDemo.find('[data-testid="overlay-staging-card"]').text()).toContain('TIME TRIALS');

    const finalsDemo = mount(OverlayView, { props: { search: '?demo=finals' } });
    expect(finalsDemo.find('[data-testid="overlay-bracket-card"]').text()).toContain('FINALS & PROGRESSION');

    const resultsDemo = mount(OverlayView, { props: { search: '?demo=results' } });
    expect(resultsDemo.find('[data-testid="overlay-stage"]').attributes('data-display-mode')).toBe(
      'event-results',
    );
    const resultsCard = resultsDemo.find('[data-testid="overlay-results-card"]');
    expect(resultsCard.exists()).toBe(true);
    expect(resultsCard.text()).toContain('FINAL RACE STANDINGS');
    expect(resultsCard.text()).toContain('VortexFPV');
    expect(resultsCard.find('[data-testid="overlay-fastest-lap-callout"]').text()).toContain(
      'KestrelRacer',
    );
    expect(resultsCard.find('[data-testid="overlay-fastest-lap-callout"]').text()).toContain(
      '16.890s',
    );
    expect(resultsCard.find('[data-fastest-lap="true"]').text()).toContain('KestrelRacer');
    expect(resultsCard.find('[data-testid="overlay-results-tt"]').text()).toContain('52.410s');
    expect(resultsCard.find('[data-testid="overlay-results-tt"]').text()).toContain('17.280s');
  });

  it('auto-switches to event-results when all Finals complete with no active heat', async () => {
    const adapter = new FakeRaceFeedAdapter();
    const clock = new FakeClock(unixMicros(DEMO_EVENT_META.updatedAt));
    const wrapper = mount(OverlayView, {
      props: { adapter, clock, search: '' },
    });

    adapter.emitConnectionChange(true);
    adapter.emitMeta(makeMeta('finalsRunning', true));
    adapter.emitBracket(DEMO_COMPLETED_BRACKET_STATE);
    adapter.emitActiveHeat(null);
    await wrapper.vm.$nextTick();

    expect(wrapper.find('[data-testid="overlay-stage"]').attributes('data-display-mode')).toBe(
      'event-results',
    );
    const resultsCard = wrapper.find('[data-testid="overlay-results-card"]');
    expect(resultsCard.exists()).toBe(true);
    expect(resultsCard.find('[data-fastest-lap="true"]').text()).toContain('KestrelRacer');
    expect(resultsCard.find('[data-testid="overlay-results-page"]').exists()).toBe(false);
  });

  it('auto-pages cleanly across 32 pilots in 2 pages every 9s while keeping header fastest-lap callout', async () => {
    vi.useFakeTimers();
    const entries = Array.from({ length: 32 }, (_, idx) => ({
      rank: idx + 1,
      pilotName: `Pilot-${idx + 1}`,
      uid: 3000 + idx,
      metric: { kind: 'threeConsecutive' as const, totalMs: 50_000 + idx * 100 },
      bestLapMs: 16_500 + idx * 20,
      runsCount: 3,
      achievedAt: 100_000 + idx * 1_000,
    }));
    const standings = entries.map((entry, idx) => ({
      pilotName: entry.pilotName,
      uid: entry.uid,
      timeTrialRank: entry.rank,
      origin: 'directSeed' as const,
      heatResults: [
        {
          heatNumber: 1,
          position: idx + 1,
          points: Math.max(1, 32 - idx),
          totalTimeMs: 51_000 + idx * 200,
          lapsCompleted: 3,
          gateReached: 18,
          finished: true,
          dns: false,
          // Pilot-28 (idx === 27) sets overall fastest race lap on Page 2
          bestLapMs: idx === 27 ? 15_432 : 16_800 + idx * 25,
          dq: false,
          adjustmentNote: null,
        },
      ],
      totalPoints: Math.max(1, 32 - idx),
      rankInFinal: idx + 1,
      advanced: false,
    }));
    const largeBracket: LiveBracketState = {
      timeTrials: entries,
      finals: [
        {
          finalIndex: 0,
          label: 'A-Final',
          heatsTotal: 1,
          heatsCompleted: 1,
          advanceCount: 0,
          completed: true,
          standings,
        },
      ],
      updatedAt: 1_700_000_000_000_000,
    };

    try {
      const adapter = new FakeRaceFeedAdapter();
      const clock = new FakeClock(unixMicros(DEMO_EVENT_META.updatedAt));
      const wrapper = mount(OverlayView, {
        props: { adapter, clock, search: '' },
      });

      adapter.emitConnectionChange(true);
      adapter.emitMeta(makeMeta('finalsRunning', true));
      adapter.emitBracket(largeBracket);
      adapter.emitActiveHeat(null);
      await wrapper.vm.$nextTick();

      const card = wrapper.find('[data-testid="overlay-results-card"]');
      expect(card.find('[data-testid="overlay-results-page"]').text()).toBe('Page 1/2');
      expect(card.find('[data-testid="overlay-fastest-lap-callout"]').text()).toContain('Pilot-28');
      expect(card.find('[data-testid="overlay-fastest-lap-callout"]').text()).toContain('15.432s');
      expect(card.text()).toContain('Pilot-16');
      expect(card.text()).not.toContain('Pilot-17');

      vi.advanceTimersByTime(9_000);
      await wrapper.vm.$nextTick();
      expect(card.find('[data-testid="overlay-results-page"]').text()).toBe('Page 2/2');
      expect(card.text()).toContain('Pilot-17');
      expect(card.text()).toContain('Pilot-32');
      expect(card.find('[data-fastest-lap="true"]').text()).toContain('Pilot-28');
      expect(card.text()).not.toContain('Pilot-16');

      vi.advanceTimersByTime(9_000);
      await wrapper.vm.$nextTick();
      expect(card.find('[data-testid="overlay-results-page"]').text()).toBe('Page 1/2');
      expect(card.text()).toContain('Pilot-16');

      wrapper.unmount();
    } finally {
      vi.useRealTimers();
    }
  });

  it('renders full A-Z bracket ladder when ?scene=bracket is requested', async () => {
    const wrapper = mount(OverlayView, {
      props: { search: '?demo=1&scene=bracket' },
    });

    const bracketCard = wrapper.find('[data-testid="overlay-bracket-card"]');
    expect(bracketCard.exists()).toBe(true);
    expect(bracketCard.text()).toContain('A-Final');
    expect(bracketCard.text()).toContain('B-Final');
    expect(bracketCard.text()).toContain('Top 1 Advance');
    expect(bracketCard.find('[data-final-state="active"]').text()).toContain('B-Final');
  });

  it('caps large brackets at 6 visible Finals and slides C..H -> B..G -> A..F as Finals progress', async () => {
    const buildFinals = (completedFrom: number): LiveBracketState['finals'] =>
      Array.from({ length: 8 }, (_, idx) => ({
        finalIndex: idx,
        label: `${String.fromCharCode(65 + idx)}-Final`,
        heatsTotal: 1,
        heatsCompleted: idx >= completedFrom ? 1 : 0,
        advanceCount: idx === 0 ? 0 : 2,
        completed: idx >= completedFrom,
        standings: [
          {
            pilotName: `Winner-${String.fromCharCode(65 + idx)}`,
            uid: 5000 + idx,
            timeTrialRank: idx + 1,
            origin: 'directSeed' as const,
            heatResults: [],
            totalPoints: idx >= completedFrom ? 10 : 0,
            rankInFinal: 1,
            advanced: false,
          },
        ],
      }));

    const adapter = new FakeRaceFeedAdapter();
    const clock = new FakeClock(unixMicros(DEMO_EVENT_META.updatedAt));
    const wrapper = mount(OverlayView, {
      props: { adapter, clock, search: '' },
    });

    adapter.emitConnectionChange(true);
    adapter.emitMeta(makeMeta('finalsRunning', true));
    adapter.emitBracket({ timeTrials: [], finals: buildFinals(8), updatedAt: 1_700_000_000_000_000 });
    adapter.emitActiveHeat(null);
    await wrapper.vm.$nextTick();

    const bracketCard = wrapper.find('[data-testid="overlay-bracket-card"]');
    expect(bracketCard.find('[data-testid="overlay-bracket-window"]').text()).toBe('C–H · 6/8 Finals');
    expect(bracketCard.findAll('.overlay-bracket-node')).toHaveLength(6);
    expect(bracketCard.text()).toContain('C-Final');
    expect(bracketCard.text()).toContain('H-Final');
    expect(bracketCard.text()).not.toContain('A-Final');

    // G completes -> F is next, window slides to B..G keeping G's results visible
    adapter.emitBracket({ timeTrials: [], finals: buildFinals(6), updatedAt: 1_700_000_000_001_000 });
    await wrapper.vm.$nextTick();
    expect(bracketCard.find('[data-testid="overlay-bracket-window"]').text()).toBe('B–G · 6/8 Finals');
    expect(bracketCard.text()).toContain('B-Final');
    expect(bracketCard.text()).toContain('G-Final');
    expect(bracketCard.text()).not.toContain('H-Final');

    // F completes -> E is next, window slides to A..F
    adapter.emitBracket({ timeTrials: [], finals: buildFinals(5), updatedAt: 1_700_000_000_002_000 });
    await wrapper.vm.$nextTick();
    expect(bracketCard.find('[data-testid="overlay-bracket-window"]').text()).toBe('A–F · 6/8 Finals');
    expect(bracketCard.text()).toContain('A-Final');
    expect(bracketCard.text()).toContain('F-Final');
    expect(bracketCard.text()).not.toContain('G-Final');
  });

  it('never marks ?demo=1 overlay as stale even far past 180_000 ms', async () => {
    vi.useFakeTimers();
    try {
      const clock = new FakeClock(unixMicros(DEMO_EVENT_META.updatedAt));
      const wrapper = mount(OverlayView, {
        props: {
          search: '?demo=1',
          clock,
        },
      });
      await wrapper.vm.$nextTick();
      expect(wrapper.find('[data-testid="overlay-position-tower"]').exists()).toBe(true);

      clock.advanceMs(3_600_000);
      vi.advanceTimersByTime(60_000);
      await wrapper.vm.$nextTick();

      expect(wrapper.find('[data-testid="overlay-stage"]').attributes('data-display-mode')).toBe(
        'heat-tower',
      );
      expect(wrapper.find('[data-testid="overlay-position-tower"]').exists()).toBe(true);
    } finally {
      vi.useRealTimers();
    }
  });
});

describe('Router & App chromeless /overlay shell', () => {
  it('registers /overlay with meta.chromeless=true and toggles overlay-mode without top nav', async () => {
    const appRouter = createAppRouter();
    expect(appRouter.resolve('/overlay').meta.chromeless).toBe(true);

    const testRouter = createRouter({
      history: createMemoryHistory(),
      routes: appRouter.getRoutes().map((r) => ({
        path: r.path,
        name: r.name ?? undefined,
        component: r.components?.default ?? OverlayView,
        meta: r.meta,
      })),
    });

    window.history.replaceState(null, '', '/overlay?demo=1');
    await testRouter.push('/overlay?demo=1');
    await testRouter.isReady();

    const wrapper = mount(App, {
      global: {
        plugins: [testRouter],
      },
    });
    await wrapper.vm.$nextTick();

    expect(wrapper.find('.top-nav').exists()).toBe(false);
    expect(wrapper.find('.app-shell').exists()).toBe(false);
    expect(wrapper.find('[data-testid="overlay-position-tower"]').exists()).toBe(true);
    expect(document.documentElement.classList.contains('overlay-mode')).toBe(true);
    expect(document.body.classList.contains('overlay-mode')).toBe(true);

    await testRouter.push('/?source=static');
    await wrapper.vm.$nextTick();

    expect(wrapper.find('.top-nav').exists()).toBe(true);
    expect(wrapper.find('.app-shell').exists()).toBe(true);
    expect(document.documentElement.classList.contains('overlay-mode')).toBe(false);
    expect(document.body.classList.contains('overlay-mode')).toBe(false);

    wrapper.unmount();
  });
});

describe('Overlay DQ heat chips', () => {
  it('renders DQ badge and adjustmentNote tooltip in OverlayBracketCard and OverlayStagingCard', () => {
    const finalNode = {
      finalIndex: 0,
      label: 'A-Final',
      heatsTotal: 2,
      heatsCompleted: 2,
      advanceCount: 0,
      completed: false,
      standings: [
        {
          pilotName: 'VortexFPV',
          uid: 1001,
          timeTrialRank: 1,
          origin: 'directSeed' as const,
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
              bestLapMs: 17_000,
              dq: true,
              adjustmentNote: 'Cut gate 4',
            },
            {
              heatNumber: 2,
              position: 2,
              points: 8,
              totalTimeMs: 53_000,
              lapsCompleted: 3,
              gateReached: 18,
              finished: true,
              dns: false,
              bestLapMs: 17_200,
              dq: false,
              adjustmentNote: null,
            },
          ],
          totalPoints: 8,
          rankInFinal: 1,
          advanced: false,
        },
      ],
    };

    const bracketWrapper = mount(OverlayBracketCard, {
      props: {
        meta: DEMO_EVENT_META,
        finals: [finalNode],
        activeFinalIndex: 0,
      },
    });
    const bracketChip = bracketWrapper.find('.heat-chip.is-dq');
    expect(bracketChip.exists()).toBe(true);
    expect(bracketChip.text()).toBe('DQ');
    expect(bracketChip.attributes('title')).toBe('Cut gate 4');
    expect(bracketWrapper.findAll('.heat-chip')[1]?.text()).toBe('8');

    const stagingWrapper = mount(OverlayStagingCard, {
      props: {
        variant: 'final',
        meta: DEMO_EVENT_META,
        finalNode,
        timeTrials: [],
      },
    });
    const stagingChip = stagingWrapper.find('.heat-chip.is-dq');
    expect(stagingChip.exists()).toBe(true);
    expect(stagingChip.text()).toBe('DQ');
    expect(stagingChip.attributes('title')).toBe('Cut gate 4');
    expect(stagingWrapper.findAll('.heat-chip')[1]?.text()).toBe('8');
  });
});
