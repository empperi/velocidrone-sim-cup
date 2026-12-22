const NUMERIC_KEY_RE = /^(?:0|[1-9]\d*)$/u;

/**
 * Narrows an unknown value to a plain string-keyed object record.
 */
export function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function parseJsonRecord(rawJson: string): Record<string, unknown> | null {
  try {
    const parsed: unknown = JSON.parse(rawJson);
    return isRecord(parsed) ? parsed : null;
  } catch {
    return null;
  }
}

/**
 * Extracts a `{ path, data }` payload from an RTDB Server-Sent Events `MessageEvent`.
 */
export function parseRtdbSseEvent(
  event: Event,
): { readonly path: string; readonly data: unknown } | null {
  if (!(event instanceof MessageEvent) || typeof event.data !== 'string') {
    return null;
  }
  const parsed = parseJsonRecord(event.data);
  if (parsed === null || typeof parsed.path !== 'string') {
    return null;
  }
  return { path: parsed.path, data: parsed.data };
}

function orNull(value: unknown): unknown {
  return value === undefined ? null : value;
}

function orFalse(value: unknown): unknown {
  return value === undefined ? false : value;
}

function orEmptyRecord(value: unknown): unknown {
  return value === undefined || value === null ? {} : value;
}

/**
 * Converts RTDB omitted arrays (`undefined`/`null`) and numeric-keyed maps into dense JS arrays.
 */
export function normalizeRtdbArray(value: unknown): unknown {
  if (value === undefined || value === null) {
    return [];
  }
  if (Array.isArray(value)) {
    return value;
  }
  if (!isRecord(value)) {
    return value;
  }
  const entries = Object.entries(value);
  if (!entries.every(([key]) => NUMERIC_KEY_RE.test(key))) {
    return value;
  }
  return entries
    .toSorted(([keyA], [keyB]) => Number(keyA) - Number(keyB))
    .map(([, item]) => item);
}

function normalizeArrayItems(
  value: unknown,
  normalizeItem: (item: unknown) => unknown,
): unknown {
  const normalized = normalizeRtdbArray(value);
  return Array.isArray(normalized) ? normalized.map(normalizeItem) : normalized;
}

function normalizeTimeTrialEntry(value: unknown): unknown {
  if (!isRecord(value)) {
    return value;
  }
  return {
    ...value,
    uid: orNull(value.uid),
    bestLapMs: orNull(value.bestLapMs),
  };
}

function normalizePilotHeatResult(value: unknown): unknown {
  if (!isRecord(value)) {
    return value;
  }
  return {
    ...value,
    position: orNull(value.position),
    totalTimeMs: orNull(value.totalTimeMs),
    bestLapMs: orNull(value.bestLapMs),
    dq: orFalse(value.dq),
    adjustmentNote: orNull(value.adjustmentNote),
  };
}

function normalizeFinalPilotStanding(value: unknown): unknown {
  if (!isRecord(value)) {
    return value;
  }
  return {
    ...value,
    uid: orNull(value.uid),
    heatResults: normalizeArrayItems(value.heatResults, normalizePilotHeatResult),
  };
}

function normalizeFinalBracketNode(value: unknown): unknown {
  if (!isRecord(value)) {
    return value;
  }
  return {
    ...value,
    standings: normalizeArrayItems(value.standings, normalizeFinalPilotStanding),
  };
}

/**
 * Normalizes an RTDB `LiveBracketState` payload so omitted empty arrays and numeric maps parse cleanly.
 */
export function normalizeLiveBracketState(value: unknown): unknown {
  if (!isRecord(value)) {
    return value;
  }
  return {
    ...value,
    timeTrials: normalizeArrayItems(value.timeTrials, normalizeTimeTrialEntry),
    finals: normalizeArrayItems(value.finals, normalizeFinalBracketNode),
  };
}

function normalizeActivePilotProgress(value: unknown): unknown {
  if (!isRecord(value)) {
    return value;
  }
  return {
    ...value,
    uid: orNull(value.uid),
  };
}

/**
 * Normalizes an RTDB `LiveActiveHeat` payload so nullable fields and numeric maps parse cleanly.
 */
export function normalizeLiveActiveHeat(value: unknown): unknown {
  if (!isRecord(value)) {
    return value;
  }
  return {
    ...value,
    finalIndex: orNull(value.finalIndex),
    countdown: orNull(value.countdown),
    pilots: normalizeArrayItems(value.pilots, normalizeActivePilotProgress),
  };
}

/**
 * Normalizes an RTDB `CupConfig` payload, restoring omitted empty `pointsByOverallRank` and `pilotAliases`.
 */
export function normalizeCupConfig(value: unknown): unknown {
  if (!isRecord(value)) {
    return value;
  }
  return {
    ...value,
    pointsByOverallRank: normalizeRtdbArray(value.pointsByOverallRank),
    pilotAliases: orEmptyRecord(value.pilotAliases),
  };
}

function normalizeOverallStanding(value: unknown): unknown {
  if (!isRecord(value)) {
    return value;
  }
  return {
    ...value,
    uid: orNull(value.uid),
    bestRaceLapMs: orNull(value.bestRaceLapMs),
  };
}

function normalizeFinalsConfig(value: unknown): unknown {
  if (!isRecord(value)) {
    return value;
  }
  return {
    ...value,
    pointsTable: normalizeRtdbArray(value.pointsTable),
  };
}

function normalizeEventConfig(value: unknown): unknown {
  if (!isRecord(value)) {
    return value;
  }
  return {
    ...value,
    finals: normalizeFinalsConfig(value.finals),
  };
}

/**
 * Normalizes an RTDB `EventResult` payload, restoring omitted empty arrays and nullable fields.
 */
export function normalizeEventResult(value: unknown): unknown {
  if (!isRecord(value)) {
    return value;
  }
  return {
    ...value,
    event: normalizeEventConfig(value.event),
    timeTrials: normalizeArrayItems(value.timeTrials, normalizeTimeTrialEntry),
    finals: normalizeArrayItems(value.finals, normalizeFinalBracketNode),
    overallStandings: normalizeArrayItems(value.overallStandings, normalizeOverallStanding),
  };
}

function toPatchBase(current: unknown): Record<string, unknown> {
  if (isRecord(current)) {
    return current;
  }
  if (Array.isArray(current)) {
    return Object.fromEntries(current.map((item, idx) => [String(idx), item]));
  }
  return {};
}

function applyPatchToRecord(
  base: Record<string, unknown>,
  patch: Record<string, unknown>,
): Record<string, unknown> {
  const retainedEntries = Object.entries(base).filter(([key]) => !Object.hasOwn(patch, key));
  const updatedEntries = Object.entries(patch).filter(
    ([, value]) => value !== null && value !== undefined,
  );
  return Object.fromEntries([...retainedEntries, ...updatedEntries]);
}

function applyLeafUpdate(current: unknown, data: unknown, isPut: boolean): unknown {
  if (isPut) {
    return data;
  }
  if (!isRecord(data)) {
    return current;
  }
  return applyPatchToRecord(toPatchBase(current), data);
}

function updateAtPath(
  current: unknown,
  segments: readonly string[],
  data: unknown,
  isPut: boolean,
): unknown {
  const [head, ...tail] = segments;
  if (head === undefined) {
    return applyLeafUpdate(current, data, isPut);
  }
  const base = toPatchBase(current);
  const updatedChild = updateAtPath(base[head], tail, data, isPut);
  if (updatedChild === null || updatedChild === undefined) {
    return Object.fromEntries(Object.entries(base).filter(([key]) => key !== head));
  }
  return { ...base, [head]: updatedChild };
}

/**
 * Applies an RTDB SSE `put` or `patch` event against an immutable JSON tree snapshot.
 */
export function applyRtdbTreeEvent(
  tree: Record<string, unknown>,
  path: string,
  data: unknown,
  isPut: boolean,
): Record<string, unknown> {
  const segments = path.split('/').filter((segment) => segment.length > 0);
  const updated = updateAtPath(tree, segments, data, isPut);
  return isRecord(updated) ? updated : {};
}
