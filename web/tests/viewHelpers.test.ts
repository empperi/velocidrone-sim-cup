import { describe, expect, it } from 'vitest';
import type { ActivePilotProgress } from '../src/generated/ActivePilotProgress';
import type { FinalBracketNode } from '../src/generated/FinalBracketNode';
import type { LiveActiveHeat } from '../src/generated/LiveActiveHeat';
import type { LiveBracketState } from '../src/generated/LiveBracketState';
import type { OverallStanding } from '../src/generated/OverallStanding';
import type { PilotHeatResult } from '../src/generated/PilotHeatResult';
import type { TimeTrialEntry } from '../src/generated/TimeTrialEntry';
import {
  computeFinalRaceStandings,
  computeLapsBehind,
  detectLapCompletions,
  eventPhaseStepIndex,
  formatHeatGap,
  formatTimeTrialGap,
  formatTimeTrialSingleLap,
  formatTimeTrialThreeLap,
  isAllFinalsCompleted,
  normalizePilotColor,
  recordGateSplits,
  resolveActiveFinalIndex,
  timeTrialTierBadge,
} from '../src/viewHelpers';

function makePilot(overrides: Partial<ActivePilotProgress> = {}): ActivePilotProgress {
  return {
    pilotName: 'Vortex',
    uid: 1001,
    position: 1,
    lap: 1,
    gate: 4,
    timeMs: 12_000,
    finished: false,
    colour: 'FFA300',
    ...overrides,
  };
}

function makeFinal(overrides: Partial<FinalBracketNode> = {}): FinalBracketNode {
  return {
    finalIndex: 0,
    label: 'A-Final',
    heatsTotal: 3,
    heatsCompleted: 0,
    advanceCount: 0,
    standings: [],
    completed: false,
    ...overrides,
  };
}

function makeHeatResult(
  heatNumber: number,
  points: number,
  bestLapMs: number | null,
): PilotHeatResult {
  return {
    heatNumber,
    position: points > 0 ? 1 : null,
    points,
    totalTimeMs: bestLapMs !== null ? bestLapMs * 3 : null,
    lapsCompleted: bestLapMs !== null ? 3 : 0,
    gateReached: bestLapMs !== null ? 18 : 0,
    finished: bestLapMs !== null,
    dns: bestLapMs === null,
    bestLapMs,
    dq: false,
    adjustmentNote: null,
  };
}

describe('viewHelpers UX helpers', () => {
  it('normalizes bare and prefixed pilot hex colors', () => {
    expect(normalizePilotColor('FFA300')).toBe('#FFA300');
    expect(normalizePilotColor(' 0cf ')).toBe('#0cf');
    expect(normalizePilotColor('#22d3ee')).toBe('#22d3ee');
    expect(normalizePilotColor('rgb(10, 20, 30)')).toBe('rgb(10, 20, 30)');
    expect(normalizePilotColor('invalid-color')).toBe('#22d3ee');
  });

  it('detects lap increments and finish transitions without firing on initial mount', () => {
    const initial = [makePilot({ lap: 1, finished: false })];
    expect(detectLapCompletions([], initial).size).toBe(0);

    const nextLap = [
      makePilot({ lap: 2, gate: 1, timeMs: 18_500 }),
      makePilot({ pilotName: 'Nova', uid: 1002, position: 2, lap: 1, gate: 9 }),
    ];
    const lapFlashes = detectLapCompletions(
      [...initial, makePilot({ pilotName: 'Nova', uid: 1002, position: 2, lap: 1, gate: 6 })],
      nextLap,
    );
    expect(lapFlashes.get('uid-1001')).toBe('lap');
    expect(lapFlashes.has('uid-1002')).toBe(false);

    const finished = [makePilot({ lap: 3, gate: 12, timeMs: 42_000, finished: true })];
    const finishFlashes = detectLapCompletions(nextLap, finished);
    expect(finishFlashes.get('uid-1001')).toBe('finish');
  });

  it('formats live heat gaps and time trial gaps accurately', () => {
    const p1 = makePilot({ position: 1, lap: 2, gate: 4, timeMs: 30_000 });
    const p2 = makePilot({
      pilotName: 'Nova',
      uid: 1002,
      position: 2,
      lap: 2,
      gate: 4,
      timeMs: 30_650,
    });
    const p3 = makePilot({
      pilotName: 'Apex',
      uid: 1003,
      position: 3,
      lap: 1,
      gate: 4,
      timeMs: 28_000,
    });
    expect(formatHeatGap(p1, p1)).toBe('LEADER');
    expect(formatHeatGap(p1, p2)).toBe('+0.650s');
    expect(formatHeatGap(p1, p3)).toBe('+1L');

    // Leader advancing to Gate 5 keeps P2's Gate 4 split gap intact and does not false-flag +1L at S/F.
    let splits = recordGateSplits(new Map(), [
      makePilot({ position: 1, lap: 1, gate: 11, timeMs: 14_000 }),
      makePilot({ pilotName: 'Nova', uid: 1002, position: 2, lap: 1, gate: 11, timeMs: 14_250 }),
    ]);
    const p1NextLap = makePilot({ position: 1, lap: 2, gate: 1, timeMs: 15_000 });
    const p2AtG11 = makePilot({
      pilotName: 'Nova',
      uid: 1002,
      position: 2,
      lap: 1,
      gate: 11,
      timeMs: 14_250,
    });
    splits = recordGateSplits(splits, [p1NextLap, p2AtG11]);
    expect(computeLapsBehind(p1NextLap, p2AtG11)).toBe(0);
    expect(formatHeatGap(p1NextLap, p2AtG11, splits)).toBe('+0.250s');

    const tt1: TimeTrialEntry = {
      rank: 1,
      pilotName: 'Vortex',
      uid: 1001,
      metric: { kind: 'threeConsecutive', totalMs: 45_000 },
      bestLapMs: 14_800,
      runsCount: 2,
      achievedAt: 100,
    };
    const tt2: TimeTrialEntry = {
      ...tt1,
      rank: 2,
      pilotName: 'Nova',
      uid: 1002,
      metric: { kind: 'threeConsecutive', totalMs: 46_250 },
    };
    const tt3: TimeTrialEntry = {
      ...tt1,
      rank: 3,
      pilotName: 'Apex',
      uid: 1003,
      metric: { kind: 'twoConsecutive', totalMs: 32_000 },
    };
    expect(formatTimeTrialGap(tt1, tt1)).toBe('P1');
    expect(formatTimeTrialGap(tt1, tt2)).toBe('+1.250s');
    expect(formatTimeTrialGap(tt1, tt3)).toBe('--');
    expect(timeTrialTierBadge(tt1.metric)).toBe('3-LAP');
    expect(timeTrialTierBadge(tt3.metric)).toBe('2-LAP');
  });

  it('resolves active Final index and event phase progress step', () => {
    const finals = [
      makeFinal({ finalIndex: 0, label: 'A-Final', completed: false }),
      makeFinal({ finalIndex: 1, label: 'B-Final', completed: false }),
    ];
    const heat: LiveActiveHeat = {
      finalIndex: 1,
      heatNumber: 1,
      phase: 'finalsRunning',
      countdown: null,
      raceActive: true,
      pilots: [],
      updatedAt: 100,
    };
    expect(resolveActiveFinalIndex(heat, finals, 'finalsRunning')).toBe(1);
    expect(resolveActiveFinalIndex(null, finals, 'finalsRunning')).toBe(1);
    expect(resolveActiveFinalIndex(heat, finals, 'bracketPreview')).toBeNull();
    expect(eventPhaseStepIndex('timeTrials')).toBe(1);
    expect(eventPhaseStepIndex('finalsRunning')).toBe(3);
  });

  it('detects all-finals completion cleanly', () => {
    expect(isAllFinalsCompleted(null)).toBe(false);
    const emptyBracket: LiveBracketState = { timeTrials: [], finals: [], updatedAt: 100 };
    expect(isAllFinalsCompleted(emptyBracket)).toBe(false);

    const partialBracket: LiveBracketState = {
      timeTrials: [],
      finals: [
        makeFinal({ finalIndex: 0, label: 'A-Final', completed: false }),
        makeFinal({ finalIndex: 1, label: 'B-Final', completed: true }),
      ],
      updatedAt: 100,
    };
    expect(isAllFinalsCompleted(partialBracket)).toBe(false);

    const completeBracket: LiveBracketState = {
      timeTrials: [],
      finals: [
        makeFinal({ finalIndex: 0, label: 'A-Final', completed: true }),
        makeFinal({ finalIndex: 1, label: 'B-Final', completed: true }),
      ],
      updatedAt: 100,
    };
    expect(isAllFinalsCompleted(completeBracket)).toBe(true);
  });

  it('computes final race standings across Finals heats, excludes Time Trials, and highlights non-winner fastest lap', () => {
    const finals: FinalBracketNode[] = [
      makeFinal({
        finalIndex: 1,
        label: 'B-Final',
        heatsTotal: 2,
        heatsCompleted: 2,
        advanceCount: 1,
        completed: true,
        standings: [
          {
            pilotName: 'Zephyr',
            uid: 1003,
            timeTrialRank: 3,
            origin: 'directSeed',
            heatResults: [
              makeHeatResult(1, 10, 17_100),
              makeHeatResult(2, 10, 16_950),
            ],
            totalPoints: 20,
            rankInFinal: 1,
            advanced: true,
          },
          {
            pilotName: 'Kestrel',
            uid: 1004,
            timeTrialRank: 4,
            origin: 'directSeed',
            heatResults: [
              makeHeatResult(1, 8, 16_420),
              makeHeatResult(2, 8, 17_300),
            ],
            totalPoints: 16,
            rankInFinal: 2,
            advanced: false,
          },
        ],
      }),
      makeFinal({
        finalIndex: 0,
        label: 'A-Final',
        heatsTotal: 2,
        heatsCompleted: 2,
        advanceCount: 0,
        completed: true,
        standings: [
          {
            pilotName: 'Vortex',
            uid: 1001,
            timeTrialRank: 1,
            origin: 'directSeed',
            heatResults: [
              makeHeatResult(1, 10, 16_800),
              makeHeatResult(2, 10, 16_750),
            ],
            totalPoints: 20,
            rankInFinal: 1,
            advanced: false,
          },
          {
            pilotName: 'Apex',
            uid: 1002,
            timeTrialRank: 2,
            origin: 'directSeed',
            heatResults: [
              makeHeatResult(1, 8, 17_050),
              makeHeatResult(2, 8, null),
            ],
            totalPoints: 16,
            rankInFinal: 2,
            advanced: false,
          },
          {
            pilotName: 'Zephyr',
            uid: 1003,
            timeTrialRank: 3,
            origin: 'bumpUp',
            heatResults: [
              makeHeatResult(1, 6, 17_400),
              makeHeatResult(2, 6, 17_320),
            ],
            totalPoints: 12,
            rankInFinal: 3,
            advanced: false,
          },
        ],
      }),
    ];

    const summary = computeFinalRaceStandings(finals);
    expect(summary.rows.map((r) => `${r.overallRank}:${r.pilotName}:${r.finalLabel}:${r.finalPoints}`)).toEqual([
      '1:Vortex:A-Final:20',
      '2:Apex:A-Final:16',
      '3:Zephyr:A-Final:12',
      '4:Kestrel:B-Final:16',
    ]);
    // Zephyr's best race lap comes from B-Final (16.950s < 17.320s in A-Final).
    expect(summary.rows[2]?.bestRaceLapMs).toBe(16_950);
    // B-Final runner-up Kestrel holds overall fastest race lap (16.420s).
    expect(summary.fastestRaceLapMs).toBe(16_420);
    expect(summary.fastestLapHolder).toBe('Kestrel');
    expect(summary.rows.map((r) => r.isFastestRaceLap)).toEqual([false, false, false, true]);

    // Legacy archived overallStandings fallback when per-heat bestLapMs are all null.
    const legacyFinals: FinalBracketNode[] = [
      makeFinal({
        finalIndex: 0,
        label: 'A-Final',
        completed: true,
        standings: [
          {
            pilotName: 'Vortex',
            uid: 1001,
            timeTrialRank: 1,
            origin: 'directSeed',
            heatResults: [makeHeatResult(1, 10, null)],
            totalPoints: 10,
            rankInFinal: 1,
            advanced: false,
          },
        ],
      }),
    ];
    const legacyOverall: OverallStanding[] = [
      {
        overallRank: 1,
        pilotName: 'Vortex',
        uid: 1001,
        timeTrialRank: 1,
        finalReached: 0,
        finalPoints: 10,
        bestRaceLapMs: 17_200,
      },
    ];
    const legacySummary = computeFinalRaceStandings(legacyFinals, legacyOverall);
    expect(legacySummary.fastestRaceLapMs).toBe(17_200);
    expect(legacySummary.rows[0]?.isFastestRaceLap).toBe(true);
  });

  it('formats Time Trial 3-lap and single-lap values across all metric tiers', () => {
    const base: Omit<TimeTrialEntry, 'metric' | 'bestLapMs'> = {
      rank: 1,
      pilotName: 'Vortex',
      uid: 1001,
      runsCount: 2,
      achievedAt: 100,
    };
    const threeLap: TimeTrialEntry = {
      ...base,
      metric: { kind: 'threeConsecutive', totalMs: 51_420 },
      bestLapMs: 16_890,
    };
    const twoLap: TimeTrialEntry = {
      ...base,
      metric: { kind: 'twoConsecutive', totalMs: 35_110 },
      bestLapMs: 17_200,
    };
    const oneLap: TimeTrialEntry = {
      ...base,
      metric: { kind: 'singleLap', bestLapMs: 18_450 },
      bestLapMs: 18_450,
    };
    const gateOnly: TimeTrialEntry = {
      ...base,
      metric: { kind: 'furthestGate', lap: 1, gate: 9, timeMs: 12_300 },
      bestLapMs: null,
    };

    expect(formatTimeTrialThreeLap(threeLap)).toBe('51.420s');
    expect(formatTimeTrialSingleLap(threeLap)).toBe('16.890s');
    expect(formatTimeTrialThreeLap(twoLap)).toBe('2L 35.110s');
    expect(formatTimeTrialThreeLap(oneLap)).toBe('1L 18.450s');
    expect(formatTimeTrialThreeLap(gateOnly)).toBe('L1 G9');
    expect(formatTimeTrialSingleLap(gateOnly)).toBe('--');
  });
});
