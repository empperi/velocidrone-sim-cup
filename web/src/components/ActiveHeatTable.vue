<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue';
import { formatRaceTimeMs } from '../clock';
import type { ActivePilotProgress } from '../generated/ActivePilotProgress';
import type { LiveActiveHeat } from '../generated/LiveActiveHeat';
import {
  detectLapCompletions,
  formatEventPhase,
  formatFinalLabel,
  formatHeatGap,
  normalizePilotColor,
  pilotRowKey,
  podiumRankClass,
  recordGateSplits,
  sortActivePilots,
  type LapCompletionKind,
} from '../viewHelpers';

const GAP_HOLD_MS = 2500;

interface FlashEntry {
  readonly kind: LapCompletionKind;
  readonly seq: number;
}

const props = defineProps<{
  readonly heat: LiveActiveHeat;
}>();

const orderedPilots = computed(() => sortActivePilots(props.heat.pilots));
const leader = computed(() => orderedPilots.value[0]);
const heatHeading = computed(
  () => `${formatFinalLabel(props.heat.finalIndex)} · Heat ${props.heat.heatNumber}`,
);

const lapFlashes = ref<Record<string, FlashEntry>>({});
const gateSplits = ref<ReadonlyMap<string, number>>(new Map());
const heldGaps = ref<Record<string, string>>({});
let previousPilots: readonly ActivePilotProgress[] = [];
let flashSeq = 0;
const clearTimers = new Map<string, number>();
const gapExpireTimers = new Map<string, number>();

function clearAllTimers(): void {
  for (const timerId of clearTimers.values()) {
    window.clearTimeout(timerId);
  }
  clearTimers.clear();
  for (const timerId of gapExpireTimers.values()) {
    window.clearTimeout(timerId);
  }
  gapExpireTimers.clear();
}

function cancelGapExpiry(key: string): void {
  const existing = gapExpireTimers.get(key);
  if (existing !== undefined) {
    window.clearTimeout(existing);
    gapExpireTimers.delete(key);
  }
}

function expireHeldGap(key: string): void {
  gapExpireTimers.delete(key);
  const rest = { ...heldGaps.value };
  delete rest[key];
  heldGaps.value = rest;
}

function scheduleGapExpiry(key: string): void {
  if (gapExpireTimers.has(key) || heldGaps.value[key] === undefined) {
    return;
  }
  const timerId = window.setTimeout(() => expireHeldGap(key), GAP_HOLD_MS);
  gapExpireTimers.set(key, timerId);
}

function resolveUpdatedGap(
  nextLeader: ActivePilotProgress | undefined,
  pilot: ActivePilotProgress,
): readonly [string, string] | null {
  const key = pilotRowKey(pilot.pilotName, pilot.uid);
  const raw = formatHeatGap(nextLeader, pilot, gateSplits.value);
  if (raw !== '--') {
    cancelGapExpiry(key);
    return [key, raw];
  }
  scheduleGapExpiry(key);
  return null;
}

function syncPilotGaps(nextPilots: readonly ActivePilotProgress[]): void {
  gateSplits.value = recordGateSplits(gateSplits.value, nextPilots);
  const sorted = sortActivePilots(nextPilots);
  const nextLeader = sorted[0];
  const updates = sorted
    .map((pilot) => resolveUpdatedGap(nextLeader, pilot))
    .filter((entry): entry is readonly [string, string] => entry !== null);
  if (updates.length > 0) {
    heldGaps.value = { ...heldGaps.value, ...Object.fromEntries(updates) };
  }
}

function clearFlashIfMatching(key: string, seq: number): void {
  clearTimers.delete(key);
  if (lapFlashes.value[key]?.seq !== seq) {
    return;
  }
  const rest = { ...lapFlashes.value };
  delete rest[key];
  lapFlashes.value = rest;
}

function triggerPilotFlash(key: string, kind: LapCompletionKind): void {
  const existing = clearTimers.get(key);
  if (existing !== undefined) {
    window.clearTimeout(existing);
  }
  flashSeq += 1;
  const seq = flashSeq;
  lapFlashes.value = { ...lapFlashes.value, [key]: { kind, seq } };
  const timerId = window.setTimeout(() => clearFlashIfMatching(key, seq), 1200);
  clearTimers.set(key, timerId);
}

watch(
  () => `${props.heat.finalIndex ?? 'tt'}:${props.heat.heatNumber}`,
  () => {
    previousPilots = [];
    clearAllTimers();
    lapFlashes.value = {};
    gateSplits.value = new Map();
    heldGaps.value = {};
  },
);

watch(
  () => props.heat.pilots,
  (nextPilots) => {
    syncPilotGaps(nextPilots);
    const completions = detectLapCompletions(previousPilots, nextPilots);
    previousPilots = nextPilots;
    for (const [key, kind] of completions) {
      triggerPilotFlash(key, kind);
    }
  },
  { immediate: true },
);

onBeforeUnmount(clearAllTimers);

function displayPilotGap(pilot: ActivePilotProgress): string {
  const raw = formatHeatGap(leader.value, pilot, gateSplits.value);
  if (raw !== '--') {
    return raw;
  }
  return heldGaps.value[pilotRowKey(pilot.pilotName, pilot.uid)] ?? '--';
}

function flashKind(pilot: ActivePilotProgress): LapCompletionKind | null {
  const entry = lapFlashes.value[pilotRowKey(pilot.pilotName, pilot.uid)];
  return entry?.kind ?? null;
}

function flashRowClass(pilot: ActivePilotProgress): string {
  const kind = flashKind(pilot);
  if (kind === 'finish') {
    return 'is-finish-flash';
  }
  if (kind === 'lap') {
    return 'is-lap-flash';
  }
  return '';
}
</script>

<template>
  <section class="panel panel-hero" data-testid="active-heat-panel">
    <div class="panel-header">
      <div>
        <h2 class="panel-title">{{ heatHeading }}</h2>
        <span class="muted">{{ formatEventPhase(heat.phase) }}</span>
      </div>
      <div class="badge-group">
        <span v-if="heat.countdown !== null" class="badge badge-amber">
          Countdown {{ heat.countdown }}
        </span>
        <span v-else-if="heat.raceActive" class="badge badge-live">
          <span class="live-dot" />
          Race Active
        </span>
        <span v-else class="badge">
          Heat Complete
        </span>
      </div>
    </div>

    <div class="table-wrap">
      <table class="heat-table">
        <colgroup>
          <col style="width: 78px">
          <col>
          <col style="width: 68px">
          <col style="width: 72px">
          <col style="width: 116px">
          <col style="width: 116px">
          <col style="width: 112px">
        </colgroup>
        <thead>
          <tr>
            <th>Pos</th>
            <th>Pilot</th>
            <th class="num">Lap</th>
            <th class="num">Gate</th>
            <th class="num">Time</th>
            <th class="num">Gap</th>
            <th>Status</th>
          </tr>
        </thead>
        <TransitionGroup name="row-move" tag="tbody">
          <tr
            v-for="pilot in orderedPilots"
            :key="pilotRowKey(pilot.pilotName, pilot.uid)"
            class="heat-pilot-row"
            :class="flashRowClass(pilot)"
            :data-lap-flash="flashKind(pilot) ?? undefined"
            :style="{ '--pilot-color': normalizePilotColor(pilot.colour) }"
          >
            <td>
              <span class="rank-pill" :class="podiumRankClass(pilot.position)">
                P{{ pilot.position }}
              </span>
            </td>
            <td>
              <div class="pilot-cell">
                <span
                  class="pilot-swatch"
                  :style="{ backgroundColor: normalizePilotColor(pilot.colour) }"
                />
                <span class="heat-pilot-name">{{ pilot.pilotName }}</span>
                <span
                  v-if="flashKind(pilot) !== null"
                  class="lap-pop-badge"
                  :class="{ 'is-finish': flashKind(pilot) === 'finish' }"
                >
                  {{ flashKind(pilot) === 'finish' ? 'FINISH!' : '+LAP' }}
                </span>
              </div>
            </td>
            <td class="num"><strong>{{ pilot.lap }}</strong></td>
            <td class="num">{{ pilot.gate }}</td>
            <td class="num">{{ formatRaceTimeMs(pilot.timeMs) }}</td>
            <td class="num muted">{{ displayPilotGap(pilot) }}</td>
            <td>
              <span v-if="pilot.finished" class="badge badge-bump">Finished</span>
              <span v-else class="badge badge-flying">Flying</span>
            </td>
          </tr>
        </TransitionGroup>
      </table>
    </div>
  </section>
</template>
