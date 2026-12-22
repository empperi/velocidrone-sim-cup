import { mount, type VueWrapper } from '@vue/test-utils';
import { defineComponent, h, type Component } from 'vue';
import { describe, expect, it, vi } from 'vitest';
import { FakeRaceFeedAdapter } from '../src/adapters/fakeAdapter';
import type { CupFeedAdapter, CupFeedCallbacks, LoadedCupDataset } from '../src/adapters/firebaseCupAdapter';
import { FakeClock, unixMicros } from '../src/clock';
import { provideCupData, type CreateCupDataStoreOptions } from '../src/composables/useCupData';
import { computeCupStandings, type RaceArchiveEntry } from '../src/cup-aggregator/aggregate';
import FinalsBracketGrid from '../src/components/FinalsBracketGrid.vue';
import type { CupConfig } from '../src/generated/CupConfig';
import type { EventResult } from '../src/generated/EventResult';
import CupStandingsView from '../src/views/CupStandingsView.vue';
import LiveRaceView from '../src/views/LiveRaceView.vue';
import RaceDetailView from '../src/views/RaceDetailView.vue';

const TEST_CONFIG: CupConfig = {
  cupId: '2026-test',
  title: '2026 Test Cup',
  pointsByOverallRank: [25, 20, 16, 13],
  participationPoints: 2,
  dropWorstNRaces: 1,
  timeTrialFirstBonus: 1,
  pilotAliases: {},
};

const RACE_ONE: RaceArchiveEntry = {
  raceSlug: '01-opener',
  result: {
    schemaVersion: 1,
    event: {
      eventId: '01-opener',
      title: 'Round 1 — Arena Opener',
      trackName: 'Arena Night',
      finals: {
        targetGroupSize: 4,
        heatsPerFinal: 3,
        pointsTable: [10, 8, 6, 4],
        tieBreakByTimeTrialRank: true,
      },
    },
    completedAt: 1_700_000_000_000_000,
    timeTrials: [
      {
        rank: 1,
        pilotName: 'VortexFPV',
        uid: 1001,
        metric: { kind: 'threeConsecutive', totalMs: 54_120 },
        bestLapMs: 17_840,
        runsCount: 3,
        achievedAt: 420_000_000,
      },
    ],
    finals: [
      {
        finalIndex: 0,
        label: 'A-Final',
        heatsTotal: 3,
        heatsCompleted: 3,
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
                totalTimeMs: 54_200,
                lapsCompleted: 3,
                gateReached: 18,
                finished: true,
                dns: false,
                bestLapMs: 17_620,
                dq: false,
                adjustmentNote: null,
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
        bestRaceLapMs: 17_620,
      },
      {
        overallRank: 2,
        pilotName: 'ApexDrone',
        uid: 1002,
        timeTrialRank: 2,
        finalReached: 0,
        finalPoints: 8,
        bestRaceLapMs: 17_410,
      },
    ],
  } satisfies EventResult,
};

const RACE_TWO: RaceArchiveEntry = {
  raceSlug: '02-gp',
  result: {
    ...RACE_ONE.result,
    event: {
      ...RACE_ONE.result.event,
      eventId: '02-gp',
      title: 'Round 2 — Stadium GP',
      trackName: 'Stadium Pro',
    },
    overallStandings: [
      {
        overallRank: 1,
        pilotName: 'ApexDrone',
        uid: 1002,
        timeTrialRank: 1,
        finalReached: 0,
        finalPoints: 10,
        bestRaceLapMs: 17_100,
      },
      {
        overallRank: 2,
        pilotName: 'VortexFPV',
        uid: 1001,
        timeTrialRank: 2,
        finalReached: 0,
        finalPoints: 8,
        bestRaceLapMs: 17_350,
      },
    ],
  },
};

const ROUTER_STUB = {
  global: {
    stubs: {
      RouterLink: {
        props: ['to'],
        template: '<a :href="to"><slot /></a>',
      },
    },
  },
};

class FakeCupFeedAdapter implements CupFeedAdapter {
  private callbacks: CupFeedCallbacks | null = null;

  public subscribe(callbacks: CupFeedCallbacks): () => void {
    this.callbacks = callbacks;
    return (): void => {
      this.callbacks = null;
    };
  }

  public emitConnectionChange(connected: boolean): void {
    this.callbacks?.onConnectionChange(connected);
  }

  public emitDatasets(datasets: readonly LoadedCupDataset[]): void {
    this.callbacks?.onDatasets(datasets);
  }
}

function mountWithCupProvider(
  childComponent: Component,
  childProps: Record<string, unknown>,
  cupOptions: CreateCupDataStoreOptions,
): VueWrapper {
  const ProviderHarness = defineComponent({
    setup() {
      provideCupData(cupOptions);
      return () => h(childComponent, childProps);
    },
  });
  return mount(ProviderHarness, ROUTER_STUB);
}

describe('CupStandingsView & RaceDetailView', () => {
  it('renders season standings with dropped-score indicators and race links', () => {
    const summary = computeCupStandings(TEST_CONFIG, [RACE_ONE, RACE_TWO]);
    const wrapper = mount(CupStandingsView, {
      ...ROUTER_STUB,
      props: {
        dataset: { cupId: TEST_CONFIG.cupId, summary },
      },
    });

    expect(wrapper.text()).toContain('2026 Test Cup');
    expect(wrapper.text()).toContain('ApexDrone');
    expect(wrapper.text()).toContain('VortexFPV');
    expect(wrapper.text()).toContain('(drop)');
    expect(wrapper.find('a[href="/cups/2026-test/races/01-opener"]').exists()).toBe(true);
  });

  it('renders multi-cup selector pills, Firebase Live/Fallback badges, and cup-scoped race routes', async () => {
    const secondConfig: CupConfig = {
      ...TEST_CONFIG,
      cupId: '2027-spring',
      title: '2027 Spring Cup',
    };
    const cupA: LoadedCupDataset = {
      cupId: TEST_CONFIG.cupId,
      summary: computeCupStandings(TEST_CONFIG, [RACE_ONE]),
    };
    const cupB: LoadedCupDataset = {
      cupId: secondConfig.cupId,
      summary: computeCupStandings(secondConfig, [RACE_TWO]),
    };

    const fakeCupAdapter = new FakeCupFeedAdapter();

    const wrapper = mountWithCupProvider(
      CupStandingsView,
      {},
      {
        search: '',
        envRtdbUrl: 'http://127.0.0.1:9005?ns=demo',
        staticDatasets: [cupA],
        createFirebaseAdapter: () => fakeCupAdapter,
      },
    );
    expect(wrapper.text()).toContain('Connecting…');

    fakeCupAdapter.emitConnectionChange(true);
    fakeCupAdapter.emitDatasets([cupA, cupB]);
    await wrapper.vm.$nextTick();

    expect(wrapper.text()).toContain('Firebase Live');
    const pills = wrapper.findAll('.cup-pill');
    expect(pills).toHaveLength(2);
    expect(pills[0]?.classes()).toContain('is-active');
    expect(wrapper.find('a[href="/cups/2026-test/races/01-opener"]').exists()).toBe(true);

    await pills[1]?.trigger('click');
    expect(pills[1]?.classes()).toContain('is-active');
    expect(wrapper.find('a[href="/cups/2027-spring/races/02-gp"]').exists()).toBe(true);

    const fallbackAdapter = new FakeCupFeedAdapter();
    const fallbackWrapper = mountWithCupProvider(
      CupStandingsView,
      {},
      {
        search: '',
        envRtdbUrl: 'http://127.0.0.1:9005?ns=demo',
        staticDatasets: [cupA],
        createFirebaseAdapter: () => fallbackAdapter,
      },
    );
    fallbackAdapter.emitConnectionChange(false);
    await fallbackWrapper.vm.$nextTick();
    expect(fallbackWrapper.text()).toContain('Static Fallback');
    expect(fallbackWrapper.text()).toContain('2026 Test Cup');
  });

  it('renders RaceDetailView by (cupId, raceSlug) and legacy (raceSlug)', async () => {
    const sharedSlugRaceInCupB: RaceArchiveEntry = {
      raceSlug: '01-opener',
      result: {
        ...RACE_ONE.result,
        event: {
          ...RACE_ONE.result.event,
          title: 'Cup B Opener Special',
          trackName: 'Cup B Track',
        },
      },
    };
    const cupA: LoadedCupDataset = {
      cupId: 'cup-a',
      summary: computeCupStandings({ ...TEST_CONFIG, cupId: 'cup-a' }, [RACE_ONE]),
    };
    const cupB: LoadedCupDataset = {
      cupId: 'cup-b',
      summary: computeCupStandings({ ...TEST_CONFIG, cupId: 'cup-b' }, [sharedSlugRaceInCupB]),
    };

    const cupBWrapper = mountWithCupProvider(
      RaceDetailView,
      { cupId: 'cup-b', raceSlug: '01-opener' },
      {
        search: '?source=static',
        staticDatasets: [cupA, cupB],
      },
    );
    expect(cupBWrapper.text()).toContain('Cup B Opener Special');
    expect(cupBWrapper.text()).toContain('Cup B Track');

    const legacyWrapper = mountWithCupProvider(
      RaceDetailView,
      { raceSlug: '01-opener' },
      {
        search: '?source=static',
        staticDatasets: [cupA, cupB],
      },
    );
    expect(legacyWrapper.text()).toContain('Round 1 — Arena Opener');
  });

  it('renders RaceDetailView overall classification, Time Trials, and Finals bracket', () => {
    const wrapper = mount(RaceDetailView, {
      ...ROUTER_STUB,
      props: {
        raceSlug: '01-opener',
        races: [RACE_ONE, RACE_TWO],
      },
    });

    expect(wrapper.text()).toContain('Round 1 — Arena Opener');
    expect(wrapper.text()).toContain('Arena Night');
    expect(wrapper.text()).toContain('Best Race Lap');
    expect(wrapper.text()).toContain('17.410s');
    expect(wrapper.find('[data-testid="race-detail-fastest-lap"]').text()).toContain('ApexDrone');
    const fastestRows = wrapper.findAll('[data-fastest-lap="true"]');
    expect(fastestRows).toHaveLength(1);
    expect(fastestRows[0]?.text()).toContain('ApexDrone');
    expect(wrapper.text()).toContain('Time Trials Qualifying');
    expect(wrapper.text()).toContain('A-Final');

    const missing = mount(RaceDetailView, {
      ...ROUTER_STUB,
      props: {
        raceSlug: 'unknown-slug',
        races: [RACE_ONE],
      },
    });
    expect(missing.find('[data-testid="race-not-found"]').exists()).toBe(true);
  });

  it('renders public empty state copy without developer paths when no cup datasets exist', () => {
    const wrapper = mountWithCupProvider(
      CupStandingsView,
      {},
      {
        search: '',
        envRtdbUrl: '',
        staticDatasets: [],
      },
    );

    expect(wrapper.text()).toContain('No Cup Seasons Published Yet');
    expect(wrapper.text()).not.toContain('data/cups/');
  });
});

describe('LiveRaceView', () => {
  it('renders live active heat updates and offline fallback via FakeRaceFeedAdapter', async () => {
    const adapter = new FakeRaceFeedAdapter();
    const clock = new FakeClock(unixMicros(1_700_000_001_000_000));
    const wrapper = mount(LiveRaceView, {
      ...ROUTER_STUB,
      props: { adapter, clock },
    });

    expect(wrapper.find('[data-testid="live-connecting"]').exists()).toBe(true);

    adapter.emitConnectionChange(true);
    adapter.emitMeta({
      eventId: '03-live',
      title: 'Live Floodlight Cup',
      trackName: 'Stadium Night',
      phase: 'finalsRunning',
      active: true,
      updatedAt: 1_700_000_000_000_000,
    });
    adapter.emitActiveHeat({
      finalIndex: 0,
      heatNumber: 1,
      phase: 'finalsRunning',
      countdown: null,
      raceActive: true,
      pilots: [
        {
          pilotName: 'VortexFPV',
          uid: 1001,
          position: 1,
          lap: 2,
          gate: 11,
          timeMs: 36_420,
          finished: false,
          colour: '#22d3ee',
        },
        {
          pilotName: 'ApexDrone',
          uid: 1002,
          position: 2,
          lap: 2,
          gate: 9,
          timeMs: 37_110,
          finished: false,
          colour: '#f59e0b',
        },
      ],
      updatedAt: 1_700_000_000_000_000,
    });
    await wrapper.vm.$nextTick();

    expect(wrapper.find('[data-testid="live-header"]').text()).toContain('Live Floodlight Cup');
    expect(wrapper.find('[data-testid="active-heat-panel"]').text()).toContain('A-Final · Heat 1');
    expect(wrapper.find('[data-testid="active-heat-panel"]').text()).toContain('36.420s');

    adapter.emitMeta({
      eventId: '03-live',
      title: 'Live Floodlight Cup',
      trackName: 'Stadium Night',
      phase: 'eventCompleted',
      active: false,
      updatedAt: 1_700_000_001_000_000,
    });
    await wrapper.vm.$nextTick();

    expect(wrapper.find('[data-testid="live-offline"]').text()).toContain(
      'Event Offline — View Latest Cup Standings',
    );
  });

  it('normalizes pilot color swatches and triggers lap/finish visual effects', async () => {
    const adapter = new FakeRaceFeedAdapter();
    const clock = new FakeClock(unixMicros(10_000));
    const wrapper = mount(LiveRaceView, {
      ...ROUTER_STUB,
      props: { adapter, clock },
    });

    adapter.emitConnectionChange(true);
    adapter.emitMeta({
      eventId: '04-lap',
      title: 'Lap Effect Cup',
      trackName: 'Arena',
      phase: 'timeTrials',
      active: true,
      updatedAt: 1_000,
    });
    adapter.emitActiveHeat({
      finalIndex: null,
      heatNumber: 1,
      phase: 'timeTrials',
      countdown: null,
      raceActive: true,
      pilots: [
        {
          pilotName: 'VortexFPV',
          uid: 1001,
          position: 1,
          lap: 1,
          gate: 8,
          timeMs: 14_000,
          finished: false,
          colour: 'FFA300',
        },
      ],
      updatedAt: 1_000,
    });
    await wrapper.vm.$nextTick();

    const swatchStyle = wrapper.find('.pilot-swatch').attributes('style') ?? '';
    expect(swatchStyle.includes('#FFA300') || swatchStyle.includes('rgb(255, 163, 0)')).toBe(true);
    expect(wrapper.find('[data-lap-flash]').exists()).toBe(false);

    adapter.emitActiveHeat({
      finalIndex: null,
      heatNumber: 1,
      phase: 'timeTrials',
      countdown: null,
      raceActive: true,
      pilots: [
        {
          pilotName: 'VortexFPV',
          uid: 1001,
          position: 1,
          lap: 2,
          gate: 1,
          timeMs: 16_200,
          finished: false,
          colour: 'FFA300',
        },
      ],
      updatedAt: 2_000,
    });
    await wrapper.vm.$nextTick();

    expect(wrapper.find('[data-lap-flash="lap"]').exists()).toBe(true);
    expect(wrapper.find('[data-testid="active-heat-panel"]').text()).toContain('+LAP');

    adapter.emitActiveHeat({
      finalIndex: null,
      heatNumber: 1,
      phase: 'timeTrials',
      countdown: null,
      raceActive: true,
      pilots: [
        {
          pilotName: 'VortexFPV',
          uid: 1001,
          position: 1,
          lap: 3,
          gate: 12,
          timeMs: 48_000,
          finished: true,
          colour: 'FFA300',
        },
      ],
      updatedAt: 3_000,
    });
    await wrapper.vm.$nextTick();

    expect(wrapper.find('[data-lap-flash="finish"]').exists()).toBe(true);
    expect(wrapper.find('[data-testid="active-heat-panel"]').text()).toContain('FINISH!');
  });

  it('shows staging lineup, distinct Final card states, cutline, and collapsible TT during Finals', async () => {
    const adapter = new FakeRaceFeedAdapter();
    const clock = new FakeClock(unixMicros(10_000));
    const wrapper = mount(LiveRaceView, {
      ...ROUTER_STUB,
      props: { adapter, clock },
    });

    adapter.emitConnectionChange(true);
    adapter.emitMeta({
      eventId: '05-finals',
      title: 'Bump-Up Finals',
      trackName: 'Stadium GP',
      phase: 'finalsRunning',
      active: true,
      updatedAt: 5_000,
    });
    adapter.emitBracket({
      timeTrials: RACE_ONE.result.timeTrials,
      finals: [
        {
          finalIndex: 0,
          label: 'A-Final',
          heatsTotal: 3,
          heatsCompleted: 0,
          advanceCount: 0,
          completed: false,
          standings: [
            {
              pilotName: 'VortexFPV',
              uid: 1001,
              timeTrialRank: 1,
              origin: 'directSeed',
              heatResults: [],
              totalPoints: 0,
              rankInFinal: 1,
              advanced: false,
            },
          ],
        },
        {
          finalIndex: 1,
          label: 'B-Final',
          heatsTotal: 2,
          heatsCompleted: 0,
          advanceCount: 1,
          completed: false,
          standings: [
            {
              pilotName: 'ApexDrone',
              uid: 1002,
              timeTrialRank: 2,
              origin: 'directSeed',
              heatResults: [],
              totalPoints: 0,
              rankInFinal: 1,
              advanced: false,
            },
            {
              pilotName: 'NovaFPV',
              uid: 1003,
              timeTrialRank: 3,
              origin: 'directSeed',
              heatResults: [],
              totalPoints: 0,
              rankInFinal: 2,
              advanced: false,
            },
          ],
        },
      ],
      updatedAt: 5_000,
    });
    adapter.emitActiveHeat({
      finalIndex: 1,
      heatNumber: 1,
      phase: 'finalsRunning',
      countdown: null,
      raceActive: false,
      pilots: [],
      updatedAt: 5_000,
    });
    await wrapper.vm.$nextTick();

    const lineup = wrapper.find('[data-testid="staging-lineup-panel"]');
    expect(lineup.exists()).toBe(true);
    expect(lineup.text()).toContain('B-Final Heat 1/2');
    expect(lineup.text()).toContain('ApexDrone');
    expect(lineup.text()).toContain('NovaFPV');

    const cards = wrapper.findAll('[data-final-state]');
    expect(cards.map((c) => c.attributes('data-final-state'))).toEqual(['upcoming', 'active']);
    expect(wrapper.find('[data-testid="finals-bracket-panel"]').text()).toContain('Top 1 advance');

    // Finals Bracket renders above Time Trials, and Time Trials starts collapsed.
    const html = wrapper.html();
    expect(html.indexOf('data-testid="finals-bracket-panel"')).toBeLessThan(
      html.indexOf('data-testid="time-trial-panel"'),
    );
    expect(wrapper.find('[data-testid="time-trial-panel"] table').exists()).toBe(false);

    await wrapper.find('[data-testid="tt-collapse-toggle"]').trigger('click');
    expect(wrapper.find('[data-testid="time-trial-panel"] table').exists()).toBe(true);
  });

  it('retains gate-split gap after leader advances and holds transient gaps for 2.5s', async () => {
    vi.useFakeTimers();
    try {
      const adapter = new FakeRaceFeedAdapter();
      const clock = new FakeClock(unixMicros(10_000));
      const wrapper = mount(LiveRaceView, {
        ...ROUTER_STUB,
        props: { adapter, clock },
      });

      adapter.emitConnectionChange(true);
      adapter.emitMeta({
        eventId: '06-gap',
        title: 'Gap Hold Cup',
        trackName: 'Arena',
        phase: 'timeTrials',
        active: true,
        updatedAt: 1_000,
      });
      adapter.emitActiveHeat({
        finalIndex: null,
        heatNumber: 1,
        phase: 'timeTrials',
        countdown: null,
        raceActive: true,
        pilots: [
          {
            pilotName: 'VortexFPV',
            uid: 1001,
            position: 1,
            lap: 1,
            gate: 4,
            timeMs: 5_000,
            finished: false,
            colour: 'FFA300',
          },
          {
            pilotName: 'ApexDrone',
            uid: 1002,
            position: 2,
            lap: 1,
            gate: 4,
            timeMs: 5_250,
            finished: false,
            colour: '00D4FF',
          },
        ],
        updatedAt: 1_000,
      });
      await wrapper.vm.$nextTick();
      expect(wrapper.find('[data-testid="active-heat-panel"]').text()).toContain('+0.250s');

      // Leader advances to Gate 5; P2 stays on Gate 4 -> split gap remains +0.250s.
      adapter.emitActiveHeat({
        finalIndex: null,
        heatNumber: 1,
        phase: 'timeTrials',
        countdown: null,
        raceActive: true,
        pilots: [
          {
            pilotName: 'VortexFPV',
            uid: 1001,
            position: 1,
            lap: 1,
            gate: 5,
            timeMs: 6_100,
            finished: false,
            colour: 'FFA300',
          },
          {
            pilotName: 'ApexDrone',
            uid: 1002,
            position: 2,
            lap: 1,
            gate: 4,
            timeMs: 5_250,
            finished: false,
            colour: '00D4FF',
          },
        ],
        updatedAt: 2_000,
      });
      await wrapper.vm.$nextTick();
      expect(wrapper.find('[data-testid="active-heat-panel"]').text()).toContain('+0.250s');

      // P2 enters Gate 6 (faster/unseen split -> '--' raw): previous +0.250s is held for 2.5s.
      adapter.emitActiveHeat({
        finalIndex: null,
        heatNumber: 1,
        phase: 'timeTrials',
        countdown: null,
        raceActive: true,
        pilots: [
          {
            pilotName: 'VortexFPV',
            uid: 1001,
            position: 1,
            lap: 1,
            gate: 6,
            timeMs: 7_200,
            finished: false,
            colour: 'FFA300',
          },
          {
            pilotName: 'ApexDrone',
            uid: 1002,
            position: 2,
            lap: 1,
            gate: 6,
            timeMs: 7_100,
            finished: false,
            colour: '00D4FF',
          },
        ],
        updatedAt: 3_000,
      });
      await wrapper.vm.$nextTick();
      expect(wrapper.find('[data-testid="active-heat-panel"]').text()).toContain('+0.250s');

      vi.advanceTimersByTime(2_600);
      await wrapper.vm.$nextTick();
      expect(wrapper.find('[data-testid="active-heat-panel"]').text()).not.toContain('+0.250s');
    } finally {
      vi.useRealTimers();
    }
  });

  it('switches to FinalRaceSummary with pending-commit badge once all Finals complete', async () => {
    const adapter = new FakeRaceFeedAdapter();
    const clock = new FakeClock(unixMicros(20_000));
    const wrapper = mount(LiveRaceView, {
      ...ROUTER_STUB,
      props: { adapter, clock },
    });

    adapter.emitConnectionChange(true);
    adapter.emitMeta({
      eventId: '07-post-finals',
      title: 'Post-Finals Summary Cup',
      trackName: 'Night Stadium',
      phase: 'finalsRunning',
      active: true,
      updatedAt: 10_000,
    });
    adapter.emitBracket({
      timeTrials: RACE_ONE.result.timeTrials,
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
                  totalTimeMs: 52_100,
                  lapsCompleted: 3,
                  gateReached: 18,
                  finished: true,
                  dns: false,
                  bestLapMs: 17_220,
                  dq: false,
                  adjustmentNote: null,
                },
              ],
              totalPoints: 10,
              rankInFinal: 1,
              advanced: false,
            },
          ],
        },
        {
          finalIndex: 1,
          label: 'B-Final',
          heatsTotal: 1,
          heatsCompleted: 1,
          advanceCount: 1,
          completed: true,
          standings: [
            {
              pilotName: 'KestrelRacer',
              uid: 1005,
              timeTrialRank: 2,
              origin: 'directSeed',
              heatResults: [
                {
                  heatNumber: 1,
                  position: 1,
                  points: 10,
                  totalTimeMs: 52_500,
                  lapsCompleted: 3,
                  gateReached: 18,
                  finished: true,
                  dns: false,
                  bestLapMs: 16_880,
                  dq: false,
                  adjustmentNote: null,
                },
              ],
              totalPoints: 10,
              rankInFinal: 1,
              advanced: false,
            },
          ],
        },
      ],
      updatedAt: 10_000,
    });
    adapter.emitActiveHeat(null);
    await wrapper.vm.$nextTick();

    expect(wrapper.find('[data-testid="pending-commit-badge"]').text()).toContain(
      'All Finals Complete · Pending Commit',
    );
    expect(wrapper.find('[data-testid="staging-lineup-panel"]').exists()).toBe(false);
    expect(wrapper.find('[data-testid="event-status-panel"]').exists()).toBe(false);

    const summary = wrapper.find('[data-testid="final-race-summary"]');
    expect(summary.exists()).toBe(true);
    expect(summary.find('[data-testid="champion-pill"]').text()).toContain('VortexFPV');
    expect(summary.find('[data-testid="fastest-race-lap-callout"]').text()).toContain('KestrelRacer');
    expect(summary.find('[data-testid="fastest-race-lap-callout"]').text()).toContain('16.880s');
    expect(summary.find('[data-fastest-lap="true"]').text()).toContain('KestrelRacer');
    expect(summary.find('[data-testid="final-summary-tt"]').text()).toContain('54.120s');
    expect(summary.find('[data-testid="final-summary-tt"]').text()).toContain('17.840s');

    expect(wrapper.find('[data-testid="finals-bracket-panel"]').exists()).toBe(true);
    expect(wrapper.find('[data-testid="time-trial-panel"]').exists()).toBe(false);
  });

  it('renders offline state when connected to an empty production RTDB returning null meta', async () => {
    const adapter = new FakeRaceFeedAdapter();
    const wrapper = mount(LiveRaceView, {
      ...ROUTER_STUB,
      props: { adapter },
    });

    adapter.emitConnectionChange(true);
    adapter.emitMeta(null);
    await wrapper.vm.$nextTick();

    expect(wrapper.find('[data-testid="live-offline"]').exists()).toBe(true);
  });

  it('renders heartbeat timeout message without live dot when meta becomes stale', async () => {
    vi.useFakeTimers();
    try {
      const baseMicros = unixMicros(1_700_000_000_000_000);
      const clock = new FakeClock(baseMicros);
      const adapter = new FakeRaceFeedAdapter();
      const wrapper = mount(LiveRaceView, {
        ...ROUTER_STUB,
        props: { adapter, clock },
      });

      adapter.emitConnectionChange(true);
      adapter.emitMeta({
        eventId: '10-stale',
        title: 'Stale Heartbeat Cup',
        trackName: 'Arena',
        phase: 'finalsRunning',
        active: true,
        updatedAt: baseMicros,
      });
      await wrapper.vm.$nextTick();
      expect(wrapper.find('.live-dot').exists()).toBe(true);

      clock.advanceMs(180_001);
      vi.advanceTimersByTime(15_000);
      await wrapper.vm.$nextTick();

      const offline = wrapper.find('[data-testid="live-offline"]');
      expect(offline.exists()).toBe(true);
      expect(offline.text()).toContain(
        'Broadcast heartbeat timed out — waiting for Race Director to reconnect.',
      );
      expect(wrapper.find('.live-dot').exists()).toBe(false);
    } finally {
      vi.useRealTimers();
    }
  });

  it('keeps dashboard visible with amber Reconnecting badge during transient disconnect', async () => {
    vi.useFakeTimers();
    try {
      const baseMicros = unixMicros(1_700_000_000_000_000);
      const clock = new FakeClock(baseMicros);
      const adapter = new FakeRaceFeedAdapter();
      const wrapper = mount(LiveRaceView, {
        ...ROUTER_STUB,
        props: { adapter, clock },
      });

      adapter.emitConnectionChange(true);
      adapter.emitMeta({
        eventId: '11-reconnect',
        title: 'Resilient Live Cup',
        trackName: 'Arena',
        phase: 'finalsRunning',
        active: true,
        updatedAt: baseMicros,
      });
      await wrapper.vm.$nextTick();
      expect(wrapper.find('.live-dot').exists()).toBe(true);
      expect(wrapper.find('[data-testid="reconnecting-badge"]').exists()).toBe(false);

      adapter.emitConnectionChange(false);
      await wrapper.vm.$nextTick();
      expect(wrapper.find('[data-testid="live-header"]').text()).toContain('Resilient Live Cup');
      expect(wrapper.find('[data-testid="live-offline"]').exists()).toBe(false);
      expect(wrapper.find('.live-dot').exists()).toBe(false);
      const badge = wrapper.find('[data-testid="reconnecting-badge"]');
      expect(badge.exists()).toBe(true);
      expect(badge.classes()).toContain('badge-amber');
      expect(badge.text()).toContain('Reconnecting…');

      adapter.emitConnectionChange(true);
      await wrapper.vm.$nextTick();
      expect(wrapper.find('[data-testid="reconnecting-badge"]').exists()).toBe(false);
      expect(wrapper.find('.live-dot').exists()).toBe(true);
    } finally {
      vi.useRealTimers();
    }
  });
});

const MOBILE_MOUNT_OPTS = {
  global: {
    stubs: {
      ...ROUTER_STUB.global.stubs,
      TransitionGroup: false,
    },
  },
};

function expectRowCells(
  wrapper: VueWrapper,
  tableSelector: string,
  cellSelectors: readonly string[],
): void {
  const table = wrapper.find(tableSelector);
  expect(table.exists(), `expected table ${tableSelector}`).toBe(true);
  const firstRow = table.find('tbody tr');
  expect(firstRow.exists(), `expected row in ${tableSelector}`).toBe(true);
  for (const selector of cellSelectors) {
    expect(firstRow.find(selector).exists(), `expected ${selector} in ${tableSelector}`).toBe(true);
  }
}

describe('Mobile responsive markup hooks', () => {
  it('exposes responsive card classes and data-labels on ActiveHeatTable', async () => {
    const adapter = new FakeRaceFeedAdapter();
    const clock = new FakeClock(unixMicros(10_000));
    const wrapper = mount(LiveRaceView, { ...MOBILE_MOUNT_OPTS, props: { adapter, clock } });
    adapter.emitConnectionChange(true);
    adapter.emitMeta({
      eventId: '08-mobile',
      title: 'Mobile Heat Cup',
      trackName: 'Arena',
      phase: 'finalsRunning',
      active: true,
      updatedAt: 1_000,
    });
    adapter.emitActiveHeat({
      finalIndex: 0,
      heatNumber: 1,
      phase: 'finalsRunning',
      countdown: null,
      raceActive: true,
      pilots: [
        {
          pilotName: 'VortexFPV',
          uid: 1001,
          position: 1,
          lap: 2,
          gate: 11,
          timeMs: 36_420,
          finished: false,
          colour: '#22d3ee',
        },
      ],
      updatedAt: 1_000,
    });
    await wrapper.vm.$nextTick();

    expectRowCells(wrapper, 'table.heat-table.responsive-card-table.responsive-heat-table', [
      'td.card-pos',
      'td.card-pilot',
      'td.num.card-metric[data-label="Lap"]',
      'td.num.card-metric[data-label="Gate"]',
      'td.num.card-metric[data-label="Time"]',
      'td.num.muted.card-metric[data-label="Gap"]',
      'td.card-status',
    ]);
  });

  it('exposes responsive card classes and data-labels on RaceDetailView and TimeTrialTable', () => {
    const wrapper = mount(RaceDetailView, {
      ...MOBILE_MOUNT_OPTS,
      props: { raceSlug: '01-opener', races: [RACE_ONE] },
    });

    expectRowCells(wrapper, 'table.responsive-card-table.responsive-overall-table', [
      'td.card-pos',
      'td.card-pilot',
      'td.num.card-metric[data-label="TT Rank"]',
      'td.card-status',
      'td.num.card-metric[data-label="Final Pts"]',
      'td.num.card-metric[data-label="Best Race Lap"]',
    ]);
    expectRowCells(wrapper, 'table.responsive-card-table.responsive-tt-table', [
      'td.card-pos',
      'td.card-pilot',
      'td.card-status',
      'td.num-inline.card-metric[data-label="Qualifying"]',
      'td.num.muted.card-metric[data-label="Gap"]',
      'td.num.card-metric[data-label="Best Lap"]',
      'td.num.card-metric[data-label="Runs"]',
    ]);
  });

  it('exposes responsive card classes and data-labels on FinalRaceSummary tables', async () => {
    const adapter = new FakeRaceFeedAdapter();
    const clock = new FakeClock(unixMicros(10_000));
    const wrapper = mount(LiveRaceView, { ...MOBILE_MOUNT_OPTS, props: { adapter, clock } });
    adapter.emitConnectionChange(true);
    adapter.emitMeta({
      eventId: '09-mobile-summary',
      title: 'Mobile Summary Cup',
      trackName: 'Arena',
      phase: 'finalsRunning',
      active: true,
      updatedAt: 2_000,
    });
    adapter.emitBracket({
      timeTrials: RACE_ONE.result.timeTrials,
      finals: RACE_ONE.result.finals,
      updatedAt: 2_000,
    });
    adapter.emitActiveHeat(null);
    await wrapper.vm.$nextTick();

    expectRowCells(wrapper, 'table.responsive-card-table.responsive-final-table', [
      'td.card-pos',
      'td.card-pilot',
      'td.card-status',
      'td.num.card-metric[data-label="Points"]',
      'td.num.card-metric[data-label="Best Race Lap"]',
    ]);
    expectRowCells(wrapper, 'table.final-tt-table.responsive-card-table.responsive-final-tt-table', [
      'td.card-pos',
      'td.card-pilot',
      'td.num.card-metric[data-label="3-Lap"]',
      'td.num.card-metric[data-label="Best Lap"]',
    ]);
  });

  it('exposes sticky wrapper and sticky Pos/Pilot columns on CupStandingsView', () => {
    const summary = computeCupStandings(TEST_CONFIG, [RACE_ONE, RACE_TWO]);
    const wrapper = mount(CupStandingsView, {
      ...MOBILE_MOUNT_OPTS,
      props: { dataset: { cupId: TEST_CONFIG.cupId, summary } },
    });

    expect(wrapper.find('.table-wrap.sticky-table-wrap').exists()).toBe(true);
    const table = wrapper.find('.sticky-table-wrap table.cup-standings-table');
    expect(table.exists()).toBe(true);
    expect(table.find('thead th.sticky-col.sticky-col-pos').exists()).toBe(true);
    expect(table.find('thead th.sticky-col.sticky-col-pilot').exists()).toBe(true);
    expect(table.find('tbody td.sticky-col.sticky-col-pos').exists()).toBe(true);
    expect(table.find('tbody td.sticky-col.sticky-col-pilot').exists()).toBe(true);
  });
});

describe('FinalsBracketGrid DQ badges', () => {
  it('renders DQ chip with is-dq class and adjustmentNote tooltip', () => {
    const wrapper = mount(FinalsBracketGrid, {
      global: { stubs: { TransitionGroup: false } },
      props: {
        finals: [
          {
            finalIndex: 0,
            label: 'A-Final',
            heatsTotal: 3,
            heatsCompleted: 2,
            advanceCount: 0,
            completed: false,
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
                    bestLapMs: 17_000,
                    dq: true,
                    adjustmentNote: 'Jump start',
                  },
                  {
                    heatNumber: 2,
                    position: null,
                    points: 0,
                    totalTimeMs: null,
                    lapsCompleted: 0,
                    gateReached: 0,
                    finished: false,
                    dns: true,
                    bestLapMs: null,
                    dq: false,
                    adjustmentNote: null,
                  },
                ],
                totalPoints: 0,
                rankInFinal: 1,
                advanced: false,
              },
            ],
          },
        ],
      },
    });

    const chips = wrapper.findAll('.heat-chip');
    expect(chips).toHaveLength(2);
    expect(chips[0]?.text()).toBe('DQ');
    expect(chips[0]?.classes()).toContain('is-dq');
    expect(chips[0]?.attributes('title')).toBe('Jump start');
    expect(chips[1]?.text()).toBe('DNS');
    expect(chips[1]?.classes()).toContain('is-dns');
    expect(chips[1]?.attributes('title')).toBeUndefined();
  });
});
