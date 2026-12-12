import type { LoadedCupDataset } from './adapters/firebaseCupAdapter';
import { formatRaceTimeMs } from './clock';
import type { CupDataSourceStatus } from './composables/useCupData';
import type { RaceArchiveEntry } from './cup-aggregator/aggregate';
import type { ActivePilotProgress } from './generated/ActivePilotProgress';
import type { EventPhase } from './generated/EventPhase';
import type { FinalBracketNode } from './generated/FinalBracketNode';
import type { FinalPilotStanding } from './generated/FinalPilotStanding';
import type { LiveActiveHeat } from './generated/LiveActiveHeat';
import type { LiveBracketState } from './generated/LiveBracketState';
import type { OverallStanding } from './generated/OverallStanding';
import type { PilotUid } from './generated/PilotUid';
import type { RaceTimeMs } from './generated/RaceTimeMs';
import type { TimeTrialEntry } from './generated/TimeTrialEntry';
import type { TimeTrialMetric } from './generated/TimeTrialMetric';

/** Kind of lap-completion animation triggered for an active pilot row. */
export type LapCompletionKind = 'lap' | 'finish';

/**
 * Normalizes Velocidrone color strings (such as bare `"FFA300"`) into valid CSS colors.
 */
export function normalizePilotColor(raw: string): string {
  const trimmed = raw.trim();
  if (/^[0-9a-fA-F]{6}$/.test(trimmed) || /^[0-9a-fA-F]{3}$/.test(trimmed)) {
    return `#${trimmed}`;
  }
  if (/^#([0-9a-fA-F]{3}|[0-9a-fA-F]{6}|[0-9a-fA-F]{8})$/.test(trimmed)) {
    return trimmed;
  }
  if (trimmed.startsWith('rgb(') || trimmed.startsWith('hsl(')) {
    return trimmed;
  }
  return '#22d3ee';
}

function classifyPilotTransition(
  prev: ActivePilotProgress | undefined,
  curr: ActivePilotProgress,
): LapCompletionKind | null {
  if (prev === undefined) {
    return null;
  }
  if (!prev.finished && curr.finished) {
    return 'finish';
  }
  if (curr.lap > prev.lap) {
    return 'lap';
  }
  return null;
}

/**
 * Returns a map of pilot row keys that just completed a full lap or finished the heat.
 */
export function detectLapCompletions(
  previous: readonly ActivePilotProgress[],
  current: readonly ActivePilotProgress[],
): ReadonlyMap<string, LapCompletionKind> {
  const prevByKey = new Map(previous.map((pilot) => [pilotRowKey(pilot.pilotName, pilot.uid), pilot]));
  const pairs = current
    .map((pilot): readonly [string, LapCompletionKind | null] => {
      const key = pilotRowKey(pilot.pilotName, pilot.uid);
      return [key, classifyPilotTransition(prevByKey.get(key), pilot)];
    })
    .filter((pair): pair is readonly [string, LapCompletionKind] => pair[1] !== null);
  return new Map(pairs);
}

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
 * Maps an {@link EventPhase} to its 0..4 step index on the live progress stepper.
 */
export function eventPhaseStepIndex(phase: EventPhase | null): number {
  switch (phase) {
    case 'lobbySetup':
    case null:
      return 0;
    case 'timeTrials':
      return 1;
    case 'bracketPreview':
      return 2;
    case 'finalsRunning':
      return 3;
    case 'eventCompleted':
      return 4;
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
 * Formats the qualifying 3-consecutive-lap total, or a compact fallback for partial tiers.
 */
export function formatTimeTrialThreeLap(entry: TimeTrialEntry): string {
  switch (entry.metric.kind) {
    case 'threeConsecutive':
      return formatRaceTimeMs(entry.metric.totalMs);
    case 'twoConsecutive':
      return `2L ${formatRaceTimeMs(entry.metric.totalMs)}`;
    case 'singleLap':
      return `1L ${formatRaceTimeMs(entry.metric.bestLapMs)}`;
    case 'furthestGate':
      return `L${entry.metric.lap} G${entry.metric.gate}`;
  }
}

/**
 * Formats a Time Trial pilot's single fastest lap, or `'--'` if none was completed.
 */
export function formatTimeTrialSingleLap(entry: TimeTrialEntry): string {
  return entry.bestLapMs !== null ? formatRaceTimeMs(entry.bestLapMs) : '--';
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
 * Returns a short badge label representing the qualifying {@link TimeTrialMetric} tier.
 */
export function timeTrialTierBadge(metric: TimeTrialMetric): string {
  switch (metric.kind) {
    case 'threeConsecutive':
      return '3-LAP';
    case 'twoConsecutive':
      return '2-LAP';
    case 'singleLap':
      return '1-LAP';
    case 'furthestGate':
      return 'GATE';
  }
}

function timeTrialMetricMs(metric: TimeTrialMetric): number | null {
  switch (metric.kind) {
    case 'threeConsecutive':
    case 'twoConsecutive':
      return metric.totalMs;
    case 'singleLap':
      return metric.bestLapMs;
    case 'furthestGate':
      return null;
  }
}

/**
 * Formats the time gap from the Time Trial leader (`P1`) when sharing the same metric tier.
 */
export function formatTimeTrialGap(
  leader: TimeTrialEntry | undefined,
  entry: TimeTrialEntry,
): string {
  if (leader === undefined || entry.rank <= 1) {
    return 'P1';
  }
  if (leader.metric.kind !== entry.metric.kind) {
    return '--';
  }
  const leaderMs = timeTrialMetricMs(leader.metric);
  const entryMs = timeTrialMetricMs(entry.metric);
  if (leaderMs !== null && entryMs !== null && entryMs >= leaderMs) {
    return `+${formatRaceTimeMs(entryMs - leaderMs)}`;
  }
  return '--';
}

/**
 * Builds the `(lap, gate)` key used to store and look up gate split timestamps.
 */
export function gateSplitKey(lap: number, gate: number): string {
  return `${lap}:${gate}`;
}

function computeMergedSplit(
  existing: ReadonlyMap<string, number>,
  pilot: ActivePilotProgress,
): readonly [string, number] | null {
  if (pilot.timeMs <= 0 || (pilot.lap === 0 && pilot.gate === 0)) {
    return null;
  }
  const key = gateSplitKey(pilot.lap, pilot.gate);
  const prev = existing.get(key);
  const best = prev === undefined ? pilot.timeMs : Math.min(prev, pilot.timeMs);
  return [key, best];
}

/**
 * Records the race leader's earliest positive heat timestamp at each `(lap, gate)`.
 */
export function recordGateSplits(
  existing: ReadonlyMap<string, number>,
  pilots: readonly ActivePilotProgress[],
): ReadonlyMap<string, number> {
  const leader = sortActivePilots(pilots)[0];
  if (leader === undefined) {
    return existing;
  }
  const entry = computeMergedSplit(existing, leader);
  if (entry === null) {
    return existing;
  }
  const next = new Map(existing);
  next.set(entry[0], entry[1]);
  return next;
}

/**
 * Computes full laps behind the leader using both lap and current gate progress.
 */
export function computeLapsBehind(
  leader: ActivePilotProgress,
  pilot: ActivePilotProgress,
): number {
  const lapDiff = leader.lap - pilot.lap;
  if (lapDiff >= 2) {
    return leader.gate >= pilot.gate ? lapDiff : lapDiff - 1;
  }
  if (lapDiff === 1 && leader.gate >= pilot.gate) {
    return 1;
  }
  return 0;
}

function lookupSplitGap(
  pilot: ActivePilotProgress,
  gateSplits: ReadonlyMap<string, number> | undefined,
): string | null {
  if (gateSplits === undefined) {
    return null;
  }
  const splitMs = gateSplits.get(gateSplitKey(pilot.lap, pilot.gate));
  if (splitMs !== undefined && pilot.timeMs >= splitMs) {
    return `+${formatRaceTimeMs(pilot.timeMs - splitMs)}`;
  }
  return null;
}

/**
 * Formats the live interval gap between `leader` and `pilot` in an active heat.
 */
export function formatHeatGap(
  leader: ActivePilotProgress | undefined,
  pilot: ActivePilotProgress,
  gateSplits?: ReadonlyMap<string, number>,
): string {
  if (leader === undefined || pilot.position <= 1) {
    return 'LEADER';
  }
  const lapsBehind = computeLapsBehind(leader, pilot);
  if (lapsBehind >= 1) {
    return `+${lapsBehind}L`;
  }
  const splitGap = lookupSplitGap(pilot, gateSplits);
  if (splitGap !== null) {
    return splitGap;
  }
  if (leader.lap === pilot.lap && pilot.timeMs >= leader.timeMs) {
    return `+${formatRaceTimeMs(pilot.timeMs - leader.timeMs)}`;
  }
  return '--';
}

/**
 * Resolves the active Final index during `finalsRunning`, or `null` outside Finals.
 */
export function resolveActiveFinalIndex(
  activeHeat: LiveActiveHeat | null,
  finals: readonly FinalBracketNode[],
  phase: EventPhase | null,
): number | null {
  if (phase !== 'finalsRunning') {
    return null;
  }
  const unfinished = finals.filter((node) => !node.completed);
  if (unfinished.length === 0) {
    return null;
  }
  const preferred = activeHeat?.finalIndex ?? null;
  if (preferred !== null && unfinished.some((node) => node.finalIndex === preferred)) {
    return preferred;
  }
  return unfinished.reduce((maxIdx, node) => Math.max(maxIdx, node.finalIndex), -1);
}

/**
 * Returns the CSS podium medallion class (`rank-1`..`rank-3`) for `rank`, or `''`.
 */
export function podiumRankClass(rank: number): string {
  if (rank === 1) {
    return 'rank-1';
  }
  if (rank === 2) {
    return 'rank-2';
  }
  if (rank === 3) {
    return 'rank-3';
  }
  return '';
}

/**
 * Builds a stable `<TransitionGroup>` row key for a pilot.
 */
export function pilotRowKey(pilotName: string, uid: PilotUid | null): string {
  return uid !== null ? `uid-${uid}` : `name-${pilotName}`;
}

function compareCodePoint(a: string, b: string): number {
  if (a < b) {
    return -1;
  }
  if (a > b) {
    return 1;
  }
  return 0;
}

/**
 * Returns active heat pilots ordered by live race position ascending.
 */
export function sortActivePilots(
  pilots: readonly ActivePilotProgress[],
): readonly ActivePilotProgress[] {
  return pilots.toSorted(
    (a, b) => a.position - b.position || compareCodePoint(a.pilotName, b.pilotName),
  );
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

/**
 * Visual badge label and CSS class for a {@link CupDataSourceStatus}.
 */
export interface CupSourceBadge {
  readonly label: string;
  readonly badgeClass: string;
}

/**
 * Maps a {@link CupDataSourceStatus} into its display badge label and CSS class.
 */
export function cupSourceBadge(status: CupDataSourceStatus): CupSourceBadge {
  switch (status) {
    case 'firebase':
      return { label: 'Firebase Live', badgeClass: 'badge-live' };
    case 'connecting':
      return { label: 'Connecting…', badgeClass: 'badge-active' };
    case 'fallback':
      return { label: 'Static Fallback', badgeClass: 'badge-amber' };
    case 'static':
      return { label: 'Static Build', badgeClass: 'badge-live' };
  }
}

/**
 * Returns `true` when at least one Final exists and every Final node is completed.
 */
export function isAllFinalsCompleted(bracket: LiveBracketState | null): boolean {
  return bracket !== null && bracket.finals.length > 0 && bracket.finals.every((node) => node.completed);
}

/**
 * Overall classification row across all Finals with cross-Final fastest race lap metadata.
 */
export interface FinalRaceStandingRow {
  readonly overallRank: number;
  readonly pilotName: string;
  readonly uid: PilotUid | null;
  readonly timeTrialRank: number;
  readonly finalLabel: string;
  readonly finalIndex: number;
  readonly finalPoints: number;
  readonly bestRaceLapMs: RaceTimeMs | null;
  readonly isFastestRaceLap: boolean;
}

/**
 * Aggregated Final Race classification and overall fastest race lap holder summary.
 */
export interface FinalRaceStandingsSummary {
  readonly rows: readonly FinalRaceStandingRow[];
  readonly fastestRaceLapMs: RaceTimeMs | null;
  readonly fastestLapHolder: string | null;
}

type BaseFinalRaceRow = Omit<FinalRaceStandingRow, 'isFastestRaceLap'>;

function collectBestHeatLapMap(finals: readonly FinalBracketNode[]): ReadonlyMap<string, RaceTimeMs> {
  const entries = finals.flatMap((node) =>
    node.standings.map((standing) => {
      const laps = standing.heatResults
        .map((hr) => hr.bestLapMs)
        .filter((ms): ms is RaceTimeMs => ms !== null);
      return [
        pilotRowKey(standing.pilotName, standing.uid),
        laps.length > 0 ? Math.min(...laps) : null,
      ] as const;
    }),
  );
  return entries.reduce((acc, [key, lapMs]) => {
    if (lapMs === null) {
      return acc;
    }
    const prev = acc.get(key);
    const next = new Map(acc);
    next.set(key, prev === undefined ? lapMs : Math.min(prev, lapMs));
    return next;
  }, new Map<string, RaceTimeMs>());
}

function buildRowsFromOverall(
  overallStandings: readonly OverallStanding[],
  finals: readonly FinalBracketNode[],
  bestLapByPilot: ReadonlyMap<string, RaceTimeMs>,
): readonly BaseFinalRaceRow[] {
  const labelByIndex = new Map(finals.map((node) => [node.finalIndex, node.label]));
  return overallStandings
    .toSorted((a, b) => a.overallRank - b.overallRank)
    .map((standing) => {
      const key = pilotRowKey(standing.pilotName, standing.uid);
      return {
        overallRank: standing.overallRank,
        pilotName: standing.pilotName,
        uid: standing.uid,
        timeTrialRank: standing.timeTrialRank,
        finalLabel: labelByIndex.get(standing.finalReached) ?? formatFinalLabel(standing.finalReached),
        finalIndex: standing.finalReached,
        finalPoints: standing.finalPoints,
        bestRaceLapMs: bestLapByPilot.get(key) ?? standing.bestRaceLapMs,
      };
    });
}

function buildRowsFromFinals(
  finals: readonly FinalBracketNode[],
  bestLapByPilot: ReadonlyMap<string, RaceTimeMs>,
): readonly BaseFinalRaceRow[] {
  const entries = sortBracketNodes(finals).flatMap((node) =>
    sortFinalStandings(node.standings)
      .filter((standing) => node.finalIndex === 0 || !standing.advanced)
      .map((standing) => ({ node, standing })),
  );
  return entries.map(({ node, standing }, idx) => {
    const key = pilotRowKey(standing.pilotName, standing.uid);
    return {
      overallRank: idx + 1,
      pilotName: standing.pilotName,
      uid: standing.uid,
      timeTrialRank: standing.timeTrialRank,
      finalLabel: node.label,
      finalIndex: node.finalIndex,
      finalPoints: standing.totalPoints,
      bestRaceLapMs: bestLapByPilot.get(key) ?? null,
    };
  });
}

/**
 * Computes overall event classification and fastest race lap across all Finals heats (excluding Time Trials).
 */
export function computeFinalRaceStandings(
  finals: readonly FinalBracketNode[],
  overallStandings?: readonly OverallStanding[],
): FinalRaceStandingsSummary {
  const bestLapByPilot = collectBestHeatLapMap(finals);
  const baseRows =
    overallStandings !== undefined && overallStandings.length > 0
      ? buildRowsFromOverall(overallStandings, finals, bestLapByPilot)
      : buildRowsFromFinals(finals, bestLapByPilot);
  const lapTimes = baseRows
    .map((row) => row.bestRaceLapMs)
    .filter((ms): ms is RaceTimeMs => ms !== null);
  const fastestRaceLapMs = lapTimes.length > 0 ? Math.min(...lapTimes) : null;
  const rows: readonly FinalRaceStandingRow[] = baseRows.map((row) => ({
    ...row,
    isFastestRaceLap: fastestRaceLapMs !== null && row.bestRaceLapMs === fastestRaceLapMs,
  }));
  const holders = rows.filter((row) => row.isFastestRaceLap).map((row) => row.pilotName);
  return {
    rows,
    fastestRaceLapMs,
    fastestLapHolder: holders.length > 0 ? holders.join(', ') : null,
  };
}

/**
 * Resolves a {@link RaceArchiveEntry} by `raceSlug`, scoping to `cupId` when provided.
 */
export function resolveCupRaceEntry(
  datasets: readonly LoadedCupDataset[],
  raceSlug: string,
  cupId?: string,
): RaceArchiveEntry | null {
  if (cupId !== undefined) {
    const cup = datasets.find((dataset) => dataset.cupId === cupId);
    return cup?.summary.races.find((entry) => entry.raceSlug === raceSlug) ?? null;
  }
  const allRaces = datasets.flatMap((dataset) => dataset.summary.races);
  return allRaces.find((entry) => entry.raceSlug === raceSlug) ?? null;
}
