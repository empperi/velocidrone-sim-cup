/**
 * Wall-clock timestamp expressed in microseconds since the Unix epoch.
 */
export type UnixMicros = number & { readonly __brand: 'UnixMicros' };

/**
 * Duration expressed in milliseconds.
 */
export type DurationMs = number & { readonly __brand: 'DurationMs' };

/**
 * Constructs a branded {@link UnixMicros} timestamp from a finite number.
 */
export function unixMicros(value: number): UnixMicros {
  return Math.trunc(value) as UnixMicros;
}

/**
 * Constructs a branded {@link DurationMs} duration from a finite number.
 */
export function durationMs(value: number): DurationMs {
  return Math.trunc(value) as DurationMs;
}

/**
 * Abstraction over current wall-clock time for deterministic testing.
 */
export interface Clock {
  /**
   * Returns the current timestamp in Unix microseconds.
   */
  now(): UnixMicros;
}

/**
 * Production {@link Clock} implementation backed by `Date.now()`.
 */
export class SystemClock implements Clock {
  /**
   * Reads the current OS wall-clock time in Unix microseconds.
   */
  public now(): UnixMicros {
    return unixMicros(Date.now() * 1000);
  }
}

/**
 * Deterministic in-memory {@link Clock} for unit and component tests.
 */
export class FakeClock implements Clock {
  private currentMicros: UnixMicros;

  /**
   * Initializes the fake clock at `initialMicros` (defaults to `1_700_000_000_000_000`).
   */
  public constructor(initialMicros: UnixMicros = unixMicros(1_700_000_000_000_000)) {
    this.currentMicros = initialMicros;
  }

  /**
   * Returns the current simulated timestamp in Unix microseconds.
   */
  public now(): UnixMicros {
    return this.currentMicros;
  }

  /**
   * Advances the simulated clock forward by `ms` milliseconds.
   */
  public advanceMs(ms: DurationMs | number): void {
    this.currentMicros = unixMicros(this.currentMicros + ms * 1000);
  }

  /**
   * Sets the simulated clock directly to `nextMicros`.
   */
  public setMicros(nextMicros: UnixMicros): void {
    this.currentMicros = nextMicros;
  }
}

/**
 * Formats a race or lap time in milliseconds (e.g. `1:23.456` or `23.456s`).
 */
export function formatRaceTimeMs(ms: number): string {
  if (!Number.isFinite(ms) || ms < 0) {
    return '--';
  }
  const rounded = Math.round(ms);
  const totalSeconds = Math.floor(rounded / 1000);
  const millis = String(rounded % 1000).padStart(3, '0');
  const minutes = Math.floor(totalSeconds / 60);
  const seconds = totalSeconds % 60;
  if (minutes > 0) {
    return `${minutes}:${String(seconds).padStart(2, '0')}.${millis}`;
  }
  return `${seconds}.${millis}s`;
}

/**
 * Formats a millisecond duration as elapsed seconds with two decimals (e.g. `23.46s`).
 */
export function formatElapsedSeconds(ms: number): string {
  if (!Number.isFinite(ms) || ms < 0) {
    return '--';
  }
  return `${(ms / 1000).toFixed(2)}s`;
}

/**
 * Formats an elapsed microsecond duration using {@link formatRaceTimeMs}.
 */
export function formatElapsedMicros(micros: number): string {
  if (!Number.isFinite(micros) || micros < 0) {
    return '--';
  }
  return formatRaceTimeMs(micros / 1000);
}
