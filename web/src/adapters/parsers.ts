import type { ActivePilotProgress } from '../generated/ActivePilotProgress';
import type { CupConfig } from '../generated/CupConfig';
import type { EventConfig } from '../generated/EventConfig';
import type { EventPhase } from '../generated/EventPhase';
import type { EventResult } from '../generated/EventResult';
import type { FinalBracketNode } from '../generated/FinalBracketNode';
import type { FinalPilotStanding } from '../generated/FinalPilotStanding';
import type { FinalsConfig } from '../generated/FinalsConfig';
import type { FinalSlotOrigin } from '../generated/FinalSlotOrigin';
import type { LiveActiveHeat } from '../generated/LiveActiveHeat';
import type { LiveBracketState } from '../generated/LiveBracketState';
import type { LiveEventMeta } from '../generated/LiveEventMeta';
import type { OverallStanding } from '../generated/OverallStanding';
import type { PilotHeatResult } from '../generated/PilotHeatResult';
import type { TimeTrialEntry } from '../generated/TimeTrialEntry';
import type { TimeTrialMetric } from '../generated/TimeTrialMetric';
import { isRecord, normalizeCupConfig, normalizeEventResult } from './rtdbNormalize';
import type { LiveFeedMessage } from './types';

export { isRecord, normalizeCupConfig, normalizeEventResult };

const EVENT_PHASES: readonly EventPhase[] = [
  'lobbySetup',
  'timeTrials',
  'bracketPreview',
  'finalsRunning',
  'eventCompleted',
];

function isFiniteNumber(value: unknown): value is number {
  return typeof value === 'number' && Number.isFinite(value);
}

function isNullableNumber(value: unknown): value is number | null {
  return value === null || isFiniteNumber(value);
}

function parseOptionalNullableLapMs(value: unknown): number | null | undefined {
  if (value === undefined) {
    return null;
  }
  return isNullableNumber(value) ? value : undefined;
}

function parseOptionalBoolean(value: unknown): boolean | null {
  if (value === undefined) {
    return false;
  }
  return typeof value === 'boolean' ? value : null;
}

function parseOptionalNullableString(value: unknown): string | null | undefined {
  if (value === undefined || value === null) {
    return null;
  }
  return typeof value === 'string' ? value : undefined;
}

function parseEventPhase(value: unknown): EventPhase | null {
  if (typeof value !== 'string') {
    return null;
  }
  return EVENT_PHASES.find((phase) => phase === value) ?? null;
}

function parseSlotOrigin(value: unknown): FinalSlotOrigin | null {
  if (value === 'directSeed' || value === 'bumpUp') {
    return value;
  }
  return null;
}

function parseArray<T>(value: unknown, parseItem: (item: unknown) => T | null): T[] | null {
  if (!Array.isArray(value)) {
    return null;
  }
  const items: unknown[] = value;
  const parsed = items.map((item) => parseItem(item));
  if (parsed.some((item) => item === null)) {
    return null;
  }
  return parsed.filter((item): item is T => item !== null);
}

function parseFurthestGateMetric(value: Record<string, unknown>): TimeTrialMetric | null {
  if (
    value.kind === 'furthestGate' &&
    isFiniteNumber(value.lap) &&
    isFiniteNumber(value.gate) &&
    isFiniteNumber(value.timeMs)
  ) {
    return { kind: 'furthestGate', lap: value.lap, gate: value.gate, timeMs: value.timeMs };
  }
  return null;
}

function parseConsecutiveMetric(
  kind: string,
  value: Record<string, unknown>,
): TimeTrialMetric | null {
  if (!isFiniteNumber(value.totalMs)) {
    return null;
  }
  if (kind === 'threeConsecutive') {
    return { kind: 'threeConsecutive', totalMs: value.totalMs };
  }
  return kind === 'twoConsecutive' ? { kind: 'twoConsecutive', totalMs: value.totalMs } : null;
}

function parseTimeTrialMetric(value: unknown): TimeTrialMetric | null {
  if (!isRecord(value) || typeof value.kind !== 'string') {
    return null;
  }
  const consecutive = parseConsecutiveMetric(value.kind, value);
  if (consecutive !== null) {
    return consecutive;
  }
  if (value.kind === 'singleLap' && isFiniteNumber(value.bestLapMs)) {
    return { kind: 'singleLap', bestLapMs: value.bestLapMs };
  }
  return parseFurthestGateMetric(value);
}

function parseTimeTrialTimings(
  value: Record<string, unknown>,
): Pick<TimeTrialEntry, 'bestLapMs' | 'runsCount' | 'achievedAt'> | null {
  if (
    !isNullableNumber(value.bestLapMs) ||
    !isFiniteNumber(value.runsCount) ||
    !isFiniteNumber(value.achievedAt)
  ) {
    return null;
  }
  return {
    bestLapMs: value.bestLapMs,
    runsCount: value.runsCount,
    achievedAt: value.achievedAt,
  };
}

function parseTimeTrialEntry(value: unknown): TimeTrialEntry | null {
  if (!isRecord(value)) {
    return null;
  }
  const metric = parseTimeTrialMetric(value.metric);
  const timings = parseTimeTrialTimings(value);
  if (
    !isFiniteNumber(value.rank) ||
    typeof value.pilotName !== 'string' ||
    !isNullableNumber(value.uid) ||
    metric === null ||
    timings === null
  ) {
    return null;
  }
  return {
    rank: value.rank,
    pilotName: value.pilotName,
    uid: value.uid,
    metric,
    ...timings,
  };
}

function parseHeatOptionalTimes(
  value: Record<string, unknown>,
): Pick<PilotHeatResult, 'position' | 'totalTimeMs' | 'finished' | 'dns' | 'bestLapMs'> | null {
  const bestLapMs = parseOptionalNullableLapMs(value.bestLapMs);
  if (
    !isNullableNumber(value.position) ||
    !isNullableNumber(value.totalTimeMs) ||
    bestLapMs === undefined ||
    typeof value.finished !== 'boolean' ||
    typeof value.dns !== 'boolean'
  ) {
    return null;
  }
  return {
    position: value.position,
    totalTimeMs: value.totalTimeMs,
    finished: value.finished,
    dns: value.dns,
    bestLapMs,
  };
}

function parseHeatOverrides(
  value: Record<string, unknown>,
): Pick<PilotHeatResult, 'dq' | 'adjustmentNote'> | null {
  const dq = parseOptionalBoolean(value.dq);
  const adjustmentNote = parseOptionalNullableString(value.adjustmentNote);
  if (dq === null || adjustmentNote === undefined) {
    return null;
  }
  return { dq, adjustmentNote };
}

function parseHeatScalars(
  value: Record<string, unknown>,
): Pick<PilotHeatResult, 'heatNumber' | 'points' | 'lapsCompleted' | 'gateReached'> | null {
  if (
    !isFiniteNumber(value.heatNumber) ||
    !isFiniteNumber(value.points) ||
    !isFiniteNumber(value.lapsCompleted) ||
    !isFiniteNumber(value.gateReached)
  ) {
    return null;
  }
  return {
    heatNumber: value.heatNumber,
    points: value.points,
    lapsCompleted: value.lapsCompleted,
    gateReached: value.gateReached,
  };
}

function parsePilotHeatResult(value: unknown): PilotHeatResult | null {
  if (!isRecord(value)) {
    return null;
  }
  const scalars = parseHeatScalars(value);
  const optional = parseHeatOptionalTimes(value);
  const overrides = parseHeatOverrides(value);
  if (scalars === null || optional === null || overrides === null) {
    return null;
  }
  return {
    ...scalars,
    ...optional,
    ...overrides,
  };
}

function parseStandingIdentity(
  value: Record<string, unknown>,
): Pick<FinalPilotStanding, 'pilotName' | 'uid' | 'timeTrialRank' | 'origin'> | null {
  const origin = parseSlotOrigin(value.origin);
  if (
    typeof value.pilotName !== 'string' ||
    !isNullableNumber(value.uid) ||
    !isFiniteNumber(value.timeTrialRank) ||
    origin === null
  ) {
    return null;
  }
  return {
    pilotName: value.pilotName,
    uid: value.uid,
    timeTrialRank: value.timeTrialRank,
    origin,
  };
}

function parseFinalPilotStanding(value: unknown): FinalPilotStanding | null {
  if (!isRecord(value)) {
    return null;
  }
  const identity = parseStandingIdentity(value);
  const heatResults = parseArray(value.heatResults, parsePilotHeatResult);
  if (
    identity === null ||
    heatResults === null ||
    !isFiniteNumber(value.totalPoints) ||
    !isFiniteNumber(value.rankInFinal) ||
    typeof value.advanced !== 'boolean'
  ) {
    return null;
  }
  return {
    ...identity,
    heatResults,
    totalPoints: value.totalPoints,
    rankInFinal: value.rankInFinal,
    advanced: value.advanced,
  };
}

function parseBracketCounts(
  value: Record<string, unknown>,
): Pick<FinalBracketNode, 'heatsTotal' | 'heatsCompleted' | 'advanceCount' | 'completed'> | null {
  if (
    !isFiniteNumber(value.heatsTotal) ||
    !isFiniteNumber(value.heatsCompleted) ||
    !isFiniteNumber(value.advanceCount) ||
    typeof value.completed !== 'boolean'
  ) {
    return null;
  }
  return {
    heatsTotal: value.heatsTotal,
    heatsCompleted: value.heatsCompleted,
    advanceCount: value.advanceCount,
    completed: value.completed,
  };
}

function parseFinalBracketNode(value: unknown): FinalBracketNode | null {
  if (!isRecord(value)) {
    return null;
  }
  const counts = parseBracketCounts(value);
  const standings = parseArray(value.standings, parseFinalPilotStanding);
  if (
    !isFiniteNumber(value.finalIndex) ||
    typeof value.label !== 'string' ||
    counts === null ||
    standings === null
  ) {
    return null;
  }
  return {
    finalIndex: value.finalIndex,
    label: value.label,
    ...counts,
    standings,
  };
}

function parseActivePilotTelemetry(
  value: Record<string, unknown>,
): Pick<ActivePilotProgress, 'position' | 'lap' | 'gate' | 'timeMs'> | null {
  if (
    !isFiniteNumber(value.position) ||
    !isFiniteNumber(value.lap) ||
    !isFiniteNumber(value.gate) ||
    !isFiniteNumber(value.timeMs)
  ) {
    return null;
  }
  return {
    position: value.position,
    lap: value.lap,
    gate: value.gate,
    timeMs: value.timeMs,
  };
}

function parseActivePilotProgress(value: unknown): ActivePilotProgress | null {
  if (!isRecord(value)) {
    return null;
  }
  const telemetry = parseActivePilotTelemetry(value);
  if (
    typeof value.pilotName !== 'string' ||
    !isNullableNumber(value.uid) ||
    typeof value.finished !== 'boolean' ||
    typeof value.colour !== 'string' ||
    telemetry === null
  ) {
    return null;
  }
  return {
    pilotName: value.pilotName,
    uid: value.uid,
    finished: value.finished,
    colour: value.colour,
    ...telemetry,
  };
}

/**
 * Parses and validates an untrusted JSON object as {@link LiveEventMeta}.
 */
export function parseLiveEventMeta(value: unknown): LiveEventMeta | null {
  if (!isRecord(value)) {
    return null;
  }
  const phase = parseEventPhase(value.phase);
  if (
    typeof value.eventId !== 'string' ||
    typeof value.title !== 'string' ||
    typeof value.trackName !== 'string' ||
    typeof value.active !== 'boolean' ||
    !isFiniteNumber(value.updatedAt) ||
    phase === null
  ) {
    return null;
  }
  return {
    eventId: value.eventId,
    title: value.title,
    trackName: value.trackName,
    phase,
    active: value.active,
    updatedAt: value.updatedAt,
  };
}

/**
 * Parses and validates an untrusted JSON object as {@link LiveBracketState}.
 */
export function parseLiveBracketState(value: unknown): LiveBracketState | null {
  if (!isRecord(value)) {
    return null;
  }
  const timeTrials = parseArray(value.timeTrials, parseTimeTrialEntry);
  const finals = parseArray(value.finals, parseFinalBracketNode);
  if (timeTrials === null || finals === null || !isFiniteNumber(value.updatedAt)) {
    return null;
  }
  return {
    timeTrials,
    finals,
    updatedAt: value.updatedAt,
  };
}

function parseActiveHeatScalars(
  value: Record<string, unknown>,
): Pick<LiveActiveHeat, 'finalIndex' | 'heatNumber' | 'countdown' | 'raceActive' | 'updatedAt'> | null {
  if (
    !isNullableNumber(value.finalIndex) ||
    !isFiniteNumber(value.heatNumber) ||
    !isNullableNumber(value.countdown) ||
    typeof value.raceActive !== 'boolean' ||
    !isFiniteNumber(value.updatedAt)
  ) {
    return null;
  }
  return {
    finalIndex: value.finalIndex,
    heatNumber: value.heatNumber,
    countdown: value.countdown,
    raceActive: value.raceActive,
    updatedAt: value.updatedAt,
  };
}

/**
 * Parses and validates an untrusted JSON object as {@link LiveActiveHeat}.
 */
export function parseLiveActiveHeat(value: unknown): LiveActiveHeat | null {
  if (!isRecord(value)) {
    return null;
  }
  const phase = parseEventPhase(value.phase);
  const pilots = parseArray(value.pilots, parseActivePilotProgress);
  const scalars = parseActiveHeatScalars(value);
  if (scalars === null || phase === null || pilots === null) {
    return null;
  }
  return {
    ...scalars,
    phase,
    pilots,
  };
}

function parseJsonSafe(rawJson: string): unknown {
  try {
    return JSON.parse(rawJson);
  } catch {
    return null;
  }
}

function parseActiveHeatEnvelope(
  tag: string,
  payload: unknown,
): LiveFeedMessage | null {
  if (tag !== 'activeHeat') {
    return null;
  }
  if (payload === null) {
    return { kind: 'activeHeat', payload: null };
  }
  const heat = parseLiveActiveHeat(payload);
  return heat !== null ? { kind: 'activeHeat', payload: heat } : null;
}

function readEnvelopeTag(parsed: Record<string, unknown>): string | null {
  if (typeof parsed.type === 'string') {
    return parsed.type;
  }
  return typeof parsed.kind === 'string' ? parsed.kind : null;
}

/**
 * Parses a raw JSON frame into a strongly typed {@link LiveFeedMessage}, or `null` if invalid.
 */
export function parseLiveFeedMessage(rawJson: string): LiveFeedMessage | null {
  const parsed = parseJsonSafe(rawJson);
  if (!isRecord(parsed)) {
    return null;
  }
  const tag = readEnvelopeTag(parsed);
  if (tag === null) {
    return null;
  }
  if (tag === 'meta') {
    const meta = parseLiveEventMeta(parsed.payload);
    return meta !== null ? { kind: 'meta', payload: meta } : null;
  }
  if (tag === 'bracket') {
    const bracket = parseLiveBracketState(parsed.payload);
    return bracket !== null ? { kind: 'bracket', payload: bracket } : null;
  }
  return parseActiveHeatEnvelope(tag, parsed.payload);
}

function parseFinalsConfig(value: unknown): FinalsConfig | null {
  if (!isRecord(value)) {
    return null;
  }
  const pointsTable = parseArray(value.pointsTable, (item) =>
    isFiniteNumber(item) ? item : null,
  );
  if (
    !isFiniteNumber(value.targetGroupSize) ||
    !isFiniteNumber(value.heatsPerFinal) ||
    typeof value.tieBreakByTimeTrialRank !== 'boolean' ||
    pointsTable === null
  ) {
    return null;
  }
  return {
    targetGroupSize: value.targetGroupSize,
    heatsPerFinal: value.heatsPerFinal,
    pointsTable,
    tieBreakByTimeTrialRank: value.tieBreakByTimeTrialRank,
  };
}

function parseEventConfig(value: unknown): EventConfig | null {
  if (!isRecord(value)) {
    return null;
  }
  const finals = parseFinalsConfig(value.finals);
  if (
    typeof value.eventId !== 'string' ||
    typeof value.title !== 'string' ||
    typeof value.trackName !== 'string' ||
    finals === null
  ) {
    return null;
  }
  return {
    eventId: value.eventId,
    title: value.title,
    trackName: value.trackName,
    finals,
  };
}

function parseOverallStandingPoints(
  value: Record<string, unknown>,
): Pick<OverallStanding, 'timeTrialRank' | 'finalReached' | 'finalPoints'> | null {
  if (
    !isFiniteNumber(value.timeTrialRank) ||
    !isFiniteNumber(value.finalReached) ||
    !isFiniteNumber(value.finalPoints)
  ) {
    return null;
  }
  return {
    timeTrialRank: value.timeTrialRank,
    finalReached: value.finalReached,
    finalPoints: value.finalPoints,
  };
}

function parseOverallStanding(value: unknown): OverallStanding | null {
  if (!isRecord(value)) {
    return null;
  }
  const points = parseOverallStandingPoints(value);
  const bestRaceLapMs = parseOptionalNullableLapMs(value.bestRaceLapMs);
  if (
    !isFiniteNumber(value.overallRank) ||
    typeof value.pilotName !== 'string' ||
    !isNullableNumber(value.uid) ||
    points === null ||
    bestRaceLapMs === undefined
  ) {
    return null;
  }
  return {
    overallRank: value.overallRank,
    pilotName: value.pilotName,
    uid: value.uid,
    ...points,
    bestRaceLapMs,
  };
}

/**
 * Parses and validates an untrusted JSON object as {@link EventResult}.
 */
export function parseEventResult(value: unknown): EventResult | null {
  if (!isRecord(value)) {
    return null;
  }
  const event = parseEventConfig(value.event);
  const timeTrials = parseArray(value.timeTrials, parseTimeTrialEntry);
  const finals = parseArray(value.finals, parseFinalBracketNode);
  const overallStandings = parseArray(value.overallStandings, parseOverallStanding);
  if (
    value.schemaVersion !== 1 ||
    !isFiniteNumber(value.completedAt) ||
    event === null ||
    timeTrials === null ||
    finals === null ||
    overallStandings === null
  ) {
    return null;
  }
  return {
    schemaVersion: value.schemaVersion,
    event,
    completedAt: value.completedAt,
    timeTrials,
    finals,
    overallStandings,
  };
}

function parseCupConfigScalars(
  value: Record<string, unknown>,
): Omit<CupConfig, 'pointsByOverallRank' | 'pilotAliases'> | null {
  if (
    typeof value.cupId !== 'string' ||
    value.cupId.length === 0 ||
    typeof value.title !== 'string' ||
    !isFiniteNumber(value.participationPoints) ||
    !isFiniteNumber(value.dropWorstNRaces) ||
    !isFiniteNumber(value.timeTrialFirstBonus)
  ) {
    return null;
  }
  return {
    cupId: value.cupId,
    title: value.title,
    participationPoints: value.participationPoints,
    dropWorstNRaces: value.dropWorstNRaces,
    timeTrialFirstBonus: value.timeTrialFirstBonus,
  };
}

function parsePilotAliases(value: unknown): CupConfig['pilotAliases'] | null {
  if (value === undefined || value === null) {
    return {};
  }
  if (!isRecord(value)) {
    return null;
  }
  const entries = Object.entries(value);
  const hasInvalidValue = entries.some(
    ([, target]) => target !== undefined && typeof target !== 'string',
  );
  if (hasInvalidValue) {
    return null;
  }
  const validEntries = entries.filter(
    (entry): entry is [string, string] => typeof entry[1] === 'string',
  );
  return Object.fromEntries(validEntries);
}

/**
 * Parses and validates an untrusted JSON object as {@link CupConfig}.
 */
export function parseCupConfig(value: unknown): CupConfig | null {
  if (!isRecord(value)) {
    return null;
  }
  const scalars = parseCupConfigScalars(value);
  const pointsByOverallRank = parseArray(value.pointsByOverallRank, (item) =>
    isFiniteNumber(item) ? item : null,
  );
  const pilotAliases = parsePilotAliases(value.pilotAliases);
  if (scalars === null || pointsByOverallRank === null || pilotAliases === null) {
    return null;
  }
  return {
    ...scalars,
    pointsByOverallRank,
    pilotAliases,
  };
}
