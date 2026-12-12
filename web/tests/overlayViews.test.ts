import { mount } from '@vue/test-utils';
import { createMemoryHistory, createRouter } from 'vue-router';
import { afterEach, describe, expect, it, vi } from 'vitest';
import App from '../src/App.vue';
import { FakeRaceFeedAdapter } from '../src/adapters/fakeAdapter';
import type { LiveActiveHeat } from '../src/generated/LiveActiveHeat';
import type { LiveBracketState } from '../src/generated/LiveBracketState';
import type { LiveEventMeta } from '../src/generated/LiveEventMeta';
import { DEMO_BRACKET_STATE, DEMO_EVENT_META } from '../src/overlay/overlayDemoData';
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
    const wrapper = mount(OverlayView, {
      props: { adapter, search: '' },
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
      const wrapper = mount(OverlayView, {
        props: { adapter, search: '' },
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
    const wrapper = mount(OverlayView, {
      props: { adapter, search: '' },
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
