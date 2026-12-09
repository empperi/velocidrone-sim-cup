import { describe, expect, it } from 'vitest';
import type { ActivePilotProgress } from '../src/generated/ActivePilotProgress';
import type { FinalBracketNode } from '../src/generated/FinalBracketNode';
import type { LiveActiveHeat } from '../src/generated/LiveActiveHeat';
import type { TimeTrialEntry } from '../src/generated/TimeTrialEntry';
import {
  computeLapsBehind,
  detectLapCompletions,
  eventPhaseStepIndex,
  formatHeatGap,
  formatTimeTrialGap,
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
});
