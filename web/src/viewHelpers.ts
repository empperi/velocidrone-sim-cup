import { formatRaceTimeMs } from './clock';
import type { ActivePilotProgress } from './generated/ActivePilotProgress';
import type { EventPhase } from './generated/EventPhase';
import type { FinalBracketNode } from './generated/FinalBracketNode';
import type { FinalPilotStanding } from './generated/FinalPilotStanding';
import type { PilotUid } from './generated/PilotUid';
import type { TimeTrialEntry } from './generated/TimeTrialEntry';
import type { TimeTrialMetric } from './generated/TimeTrialMetric';

/**
 * Formats an {@link EventPhase} enum value for UI display badges.
 */
export function formatEventPhase(phase: EventPhase): string {
  switch (phase) {
    case 'lobbySetup':
      return 'Lobby Setup';
    case 'timeTrials':
      return 'Time Trials';
    case 'bracketPreview':
      return 'Bracket Preview';
    case 'finalsRunning':
      return 'Finals Running';
    case 'eventCompleted':
      return 'Event Completed';
  }
}

/**
 * Formats a zero-based Final index (`0` -> `A-Final`), or `Time Trials` when `null`.
 */
export function formatFinalLabel(finalIndex: number | null): string {
  if (finalIndex === null) {
    return 'Time Trials';
  }
  const letter = String.fromCharCode(65 + Math.max(0, Math.min(25, finalIndex)));
  return `${letter}-Final`;
}

/**
 * Formats a {@link TimeTrialMetric} tier into a compact leaderboard string.
 */
export function formatTimeTrialMetric(metric: TimeTrialMetric): string {
  switch (metric.kind) {
    case 'threeConsecutive':
      return `3L ${formatRaceTimeMs(metric.totalMs)}`;
    case 'twoConsecutive':
      return `2L ${formatRaceTimeMs(metric.totalMs)}`;
    case 'singleLap':
      return `1L ${formatRaceTimeMs(metric.bestLapMs)}`;
    case 'furthestGate':
      return `L${metric.lap} G${metric.gate} (${formatRaceTimeMs(metric.timeMs)})`;
  }
}

/**
 * Builds a stable `<TransitionGroup>` row key for a pilot.
 */
export function pilotRowKey(pilotName: string, uid: PilotUid | null): string {
  return uid !== null ? `uid-${uid}` : `name-${pilotName}`;
}

/**
 * Returns active heat pilots ordered by live race position ascending.
 */
export function sortActivePilots(
  pilots: readonly ActivePilotProgress[],
): readonly ActivePilotProgress[] {
  return pilots.toSorted((a, b) => a.position - b.position);
}

/**
 * Returns Time Trial entries ordered by qualifying rank ascending.
 */
export function sortTimeTrialEntries(
  entries: readonly TimeTrialEntry[],
): readonly TimeTrialEntry[] {
  return entries.toSorted((a, b) => a.rank - b.rank);
}

/**
 * Returns Finals bracket nodes ordered from `A-Final` (`0`) downward.
 */
export function sortBracketNodes(finals: readonly FinalBracketNode[]): readonly FinalBracketNode[] {
  return finals.toSorted((a, b) => a.finalIndex - b.finalIndex);
}

/**
 * Returns a Final's standings ordered by `rankInFinal` ascending.
 */
export function sortFinalStandings(
  standings: readonly FinalPilotStanding[],
): readonly FinalPilotStanding[] {
  return standings.toSorted((a, b) => a.rankInFinal - b.rankInFinal);
}
