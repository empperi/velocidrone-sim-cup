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
