import { computed, onBeforeUnmount, ref, watch, type ComputedRef } from 'vue';
import type { ActivePilotProgress } from '../generated/ActivePilotProgress';
import type { LiveActiveHeat } from '../generated/LiveActiveHeat';
import {
  detectLapCompletions,
  formatHeatGap,
  pilotRowKey,
  recordGateSplits,
  sortActivePilots,
  type LapCompletionKind,
} from '../viewHelpers';

const GAP_HOLD_MS = 2500;
const FLASH_DURATION_MS = 1200;

interface FlashEntry {
  readonly kind: LapCompletionKind;
  readonly seq: number;
}

/**
 * Reactive heat standings, held gate-split gaps, and lap-completion flash helpers.
 */
export interface ActiveHeatTimingState {
  readonly orderedPilots: ComputedRef<readonly ActivePilotProgress[]>;
  readonly leader: ComputedRef<ActivePilotProgress | undefined>;
  readonly displayPilotGap: (pilot: ActivePilotProgress) => string;
  readonly flashKind: (pilot: ActivePilotProgress) => LapCompletionKind | null;
  readonly flashRowClass: (pilot: ActivePilotProgress) => string;
}

function clearTimerMap(timers: Map<string, number>): void {
  for (const timerId of timers.values()) {
    window.clearTimeout(timerId);
  }
  timers.clear();
}

function omitRecordKey<T>(record: Record<string, T>, key: string): Record<string, T> {
  const rest = { ...record };
  delete rest[key];
  return rest;
}

class HeatTimingTracker {
  public readonly lapFlashes = ref<Record<string, FlashEntry>>({});
  public readonly gateSplits = ref<ReadonlyMap<string, number>>(new Map());
  public readonly heldGaps = ref<Record<string, string>>({});
  private previousPilots: readonly ActivePilotProgress[] = [];
  private flashSeq = 0;
  private readonly clearTimers = new Map<string, number>();
  private readonly gapExpireTimers = new Map<string, number>();

  public clearAll(): void {
    clearTimerMap(this.clearTimers);
    clearTimerMap(this.gapExpireTimers);
  }

  public resetHeat(): void {
    this.previousPilots = [];
    this.clearAll();
    this.lapFlashes.value = {};
    this.gateSplits.value = new Map();
    this.heldGaps.value = {};
  }

  public handlePilotsChange(nextPilots: readonly ActivePilotProgress[]): void {
    this.syncPilotGaps(nextPilots);
    const completions = detectLapCompletions(this.previousPilots, nextPilots);
    this.previousPilots = nextPilots;
    for (const [key, kind] of completions) {
      this.triggerPilotFlash(key, kind);
    }
  }

  public displayPilotGap(
    leader: ActivePilotProgress | undefined,
    pilot: ActivePilotProgress,
  ): string {
    const raw = formatHeatGap(leader, pilot, this.gateSplits.value);
    if (raw !== '--') {
      return raw;
    }
    return this.heldGaps.value[pilotRowKey(pilot.pilotName, pilot.uid)] ?? '--';
  }

  public flashKind(pilot: ActivePilotProgress): LapCompletionKind | null {
    const entry = this.lapFlashes.value[pilotRowKey(pilot.pilotName, pilot.uid)];
    return entry !== undefined ? entry.kind : null;
  }

  public flashRowClass(pilot: ActivePilotProgress): string {
    const kind = this.flashKind(pilot);
    if (kind === 'finish') {
      return 'is-finish-flash';
    }
    if (kind === 'lap') {
      return 'is-lap-flash';
    }
    return '';
  }

  private cancelGapExpiry(key: string): void {
    const existing = this.gapExpireTimers.get(key);
    if (existing !== undefined) {
      window.clearTimeout(existing);
      this.gapExpireTimers.delete(key);
    }
  }

  private expireHeldGap(key: string): void {
    this.gapExpireTimers.delete(key);
    this.heldGaps.value = omitRecordKey(this.heldGaps.value, key);
  }

  private scheduleGapExpiry(key: string): void {
    if (this.gapExpireTimers.has(key) || this.heldGaps.value[key] === undefined) {
      return;
    }
    const timerId = window.setTimeout(() => this.expireHeldGap(key), GAP_HOLD_MS);
    this.gapExpireTimers.set(key, timerId);
  }

  private resolveUpdatedGap(
    nextLeader: ActivePilotProgress | undefined,
    pilot: ActivePilotProgress,
  ): readonly [string, string] | null {
    const key = pilotRowKey(pilot.pilotName, pilot.uid);
    const raw = formatHeatGap(nextLeader, pilot, this.gateSplits.value);
    if (raw !== '--') {
      this.cancelGapExpiry(key);
      return [key, raw];
    }
    this.scheduleGapExpiry(key);
    return null;
  }

  private syncPilotGaps(nextPilots: readonly ActivePilotProgress[]): void {
    this.gateSplits.value = recordGateSplits(this.gateSplits.value, nextPilots);
    const sorted = sortActivePilots(nextPilots);
    const nextLeader = sorted[0];
    const updates = sorted
      .map((pilot) => this.resolveUpdatedGap(nextLeader, pilot))
      .filter((entry): entry is readonly [string, string] => entry !== null);
    if (updates.length > 0) {
      this.heldGaps.value = { ...this.heldGaps.value, ...Object.fromEntries(updates) };
    }
  }

  private clearFlashIfMatching(key: string, seq: number): void {
    this.clearTimers.delete(key);
    if (this.lapFlashes.value[key]?.seq !== seq) {
      return;
    }
    this.lapFlashes.value = omitRecordKey(this.lapFlashes.value, key);
  }

  private triggerPilotFlash(key: string, kind: LapCompletionKind): void {
    const existing = this.clearTimers.get(key);
    if (existing !== undefined) {
      window.clearTimeout(existing);
    }
    this.flashSeq += 1;
    const seq = this.flashSeq;
    this.lapFlashes.value = { ...this.lapFlashes.value, [key]: { kind, seq } };
    const timerId = window.setTimeout(() => this.clearFlashIfMatching(key, seq), FLASH_DURATION_MS);
    this.clearTimers.set(key, timerId);
  }
}

/**
 * Tracks ordered pilots, 2.5s held gate-split intervals, and `+LAP`/`FINISH!` flash states for a heat.
 */
export function useActiveHeatTiming(getHeat: () => LiveActiveHeat): ActiveHeatTimingState {
  const tracker = new HeatTimingTracker();
  const orderedPilots = computed(() => sortActivePilots(getHeat().pilots));
  const leader = computed(() => orderedPilots.value[0]);

  watch(
    () => {
      const heat = getHeat();
      return `${heat.finalIndex ?? 'tt'}:${heat.heatNumber}`;
    },
    () => {
      tracker.resetHeat();
    },
  );

  watch(
    () => getHeat().pilots,
    (nextPilots) => {
      tracker.handlePilotsChange(nextPilots);
    },
    { immediate: true },
  );

  onBeforeUnmount(() => {
    tracker.clearAll();
  });

  return {
    orderedPilots,
    leader,
    displayPilotGap: (pilot) => tracker.displayPilotGap(leader.value, pilot),
    flashKind: (pilot) => tracker.flashKind(pilot),
    flashRowClass: (pilot) => tracker.flashRowClass(pilot),
  };
}
