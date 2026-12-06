import { mount } from '@vue/test-utils';
import { describe, expect, it } from 'vitest';
import { FakeRaceFeedAdapter } from '../src/adapters/fakeAdapter';
import { computeCupStandings, type RaceArchiveEntry } from '../src/cup-aggregator/aggregate';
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
      {
        overallRank: 2,
        pilotName: 'ApexDrone',
        uid: 1002,
        timeTrialRank: 2,
        finalReached: 0,
        finalPoints: 8,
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
      },
      {
        overallRank: 2,
        pilotName: 'VortexFPV',
        uid: 1001,
        timeTrialRank: 2,
        finalReached: 0,
        finalPoints: 8,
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
    expect(wrapper.find('a[href="/races/01-opener"]').exists()).toBe(true);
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
});

describe('LiveRaceView', () => {
  it('renders live active heat updates and offline fallback via FakeRaceFeedAdapter', async () => {
    const adapter = new FakeRaceFeedAdapter();
    const wrapper = mount(LiveRaceView, {
      ...ROUTER_STUB,
      props: { adapter },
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
});
