import type { LiveActiveHeat } from '../generated/LiveActiveHeat';
import type { LiveBracketState } from '../generated/LiveBracketState';
import type { LiveEventMeta } from '../generated/LiveEventMeta';

const DEMO_UPDATED_AT = 1_700_000_000_000_000;

/**
 * Deterministic demo event metadata used when `/overlay?demo=1` is active.
 */
export const DEMO_EVENT_META: LiveEventMeta = {
  eventId: 'demo-overlay-2026',
  title: 'Velocidrone Broadcast Cup',
  trackName: 'Night Stadium GP',
  phase: 'finalsRunning',
  active: true,
  updatedAt: DEMO_UPDATED_AT,
};

/**
 * Deterministic demo metadata for Time Trials intermission preview (`?demo=tt`).
 */
export const DEMO_TT_META: LiveEventMeta = {
  eventId: 'demo-overlay-2026',
  title: 'Velocidrone Broadcast Cup',
  trackName: 'Night Stadium GP',
  phase: 'timeTrials',
  active: true,
  updatedAt: DEMO_UPDATED_AT,
};

/**
 * Deterministic 6-pilot Time Trials and `A-Final` / `B-Final` bump-up bracket fixture.
 */
export const DEMO_BRACKET_STATE: LiveBracketState = {
  timeTrials: [
    {
      rank: 1,
      pilotName: 'VortexFPV',
      uid: 1001,
      metric: { kind: 'threeConsecutive', totalMs: 52_410 },
      bestLapMs: 17_280,
      runsCount: 3,
      achievedAt: 410_000_000,
    },
    {
      rank: 2,
      pilotName: 'ApexDrone',
      uid: 1002,
      metric: { kind: 'threeConsecutive', totalMs: 53_190 },
      bestLapMs: 17_540,
      runsCount: 3,
      achievedAt: 425_000_000,
    },
    {
      rank: 3,
      pilotName: 'NovaFPV',
      uid: 1003,
      metric: { kind: 'threeConsecutive', totalMs: 54_080 },
      bestLapMs: 17_810,
      runsCount: 3,
      achievedAt: 440_000_000,
    },
    {
      rank: 4,
      pilotName: 'ZephyrQuad',
      uid: 1004,
      metric: { kind: 'twoConsecutive', totalMs: 36_420 },
      bestLapMs: 18_090,
      runsCount: 2,
      achievedAt: 455_000_000,
    },
    {
      rank: 5,
      pilotName: 'KestrelRacer',
      uid: 1005,
      metric: { kind: 'twoConsecutive', totalMs: 37_150 },
      bestLapMs: 18_420,
      runsCount: 2,
      achievedAt: 470_000_000,
    },
    {
      rank: 6,
      pilotName: 'PulseFPV',
      uid: 1006,
      metric: { kind: 'singleLap', bestLapMs: 18_790 },
      bestLapMs: 18_790,
      runsCount: 2,
      achievedAt: 485_000_000,
    },
  ],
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
        {
          pilotName: 'ApexDrone',
          uid: 1002,
          timeTrialRank: 2,
          origin: 'directSeed',
          heatResults: [],
          totalPoints: 0,
          rankInFinal: 2,
          advanced: false,
        },
        {
          pilotName: 'NovaFPV',
          uid: 1003,
          timeTrialRank: 3,
          origin: 'directSeed',
          heatResults: [],
          totalPoints: 0,
          rankInFinal: 3,
          advanced: false,
        },
      ],
    },
    {
      finalIndex: 1,
      label: 'B-Final',
      heatsTotal: 2,
      heatsCompleted: 1,
      advanceCount: 1,
      completed: false,
      standings: [
        {
          pilotName: 'ZephyrQuad',
          uid: 1004,
          timeTrialRank: 4,
          origin: 'directSeed',
          heatResults: [
            {
              heatNumber: 1,
              position: 1,
              points: 10,
              totalTimeMs: 54_820,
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
        {
          pilotName: 'KestrelRacer',
          uid: 1005,
          timeTrialRank: 5,
          origin: 'directSeed',
          heatResults: [
            {
              heatNumber: 1,
              position: 2,
              points: 8,
              totalTimeMs: 55_390,
              lapsCompleted: 3,
              gateReached: 18,
              finished: true,
              dns: false,
            },
          ],
          totalPoints: 8,
          rankInFinal: 2,
          advanced: false,
        },
        {
          pilotName: 'PulseFPV',
          uid: 1006,
          timeTrialRank: 6,
          origin: 'directSeed',
          heatResults: [
            {
              heatNumber: 1,
              position: 3,
              points: 6,
              totalTimeMs: 56_240,
              lapsCompleted: 3,
              gateReached: 18,
              finished: true,
              dns: false,
            },
          ],
          totalPoints: 6,
          rankInFinal: 3,
          advanced: false,
        },
      ],
    },
  ],
  updatedAt: DEMO_UPDATED_AT,
};

/**
 * Deterministic active heat telemetry snapshot for `/overlay?demo=1`.
 */
export const DEMO_ACTIVE_HEAT: LiveActiveHeat = {
  finalIndex: 1,
  heatNumber: 2,
  phase: 'finalsRunning',
  countdown: null,
  raceActive: true,
  pilots: [
    {
      pilotName: 'ZephyrQuad',
      uid: 1004,
      position: 1,
      lap: 2,
      gate: 11,
      timeMs: 36_140,
      finished: false,
      colour: '#22d3ee',
    },
    {
      pilotName: 'KestrelRacer',
      uid: 1005,
      position: 2,
      lap: 2,
      gate: 11,
      timeMs: 36_552,
      finished: false,
      colour: '#f59e0b',
    },
    {
      pilotName: 'PulseFPV',
      uid: 1006,
      position: 3,
      lap: 2,
      gate: 10,
      timeMs: 36_980,
      finished: false,
      colour: '#10b981',
    },
  ],
  updatedAt: DEMO_UPDATED_AT,
};

/**
 * Deterministic pre-race countdown heat snapshot for `/overlay?demo=countdown`.
 */
export const DEMO_COUNTDOWN_HEAT: LiveActiveHeat = {
  finalIndex: 1,
  heatNumber: 2,
  phase: 'finalsRunning',
  countdown: 3,
  raceActive: false,
  pilots: [],
  updatedAt: DEMO_UPDATED_AT,
};
