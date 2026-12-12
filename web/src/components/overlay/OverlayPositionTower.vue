<script setup lang="ts">
import { computed } from 'vue';
import { formatRaceTimeMs } from '../../clock';
import { useActiveHeatTiming } from '../../composables/useActiveHeatTiming';
import type { ActivePilotProgress } from '../../generated/ActivePilotProgress';
import type { FinalBracketNode } from '../../generated/FinalBracketNode';
import type { LiveActiveHeat } from '../../generated/LiveActiveHeat';
import type { LiveEventMeta } from '../../generated/LiveEventMeta';
import {
  formatCountdownLabel,
  formatTowerHeatBadge,
} from '../../overlay/overlayHelpers';
import {
  normalizePilotColor,
  pilotRowKey,
  podiumRankClass,
} from '../../viewHelpers';

const props = defineProps<{
  readonly heat: LiveActiveHeat;
  readonly meta: LiveEventMeta | null;
  readonly activeFinal: FinalBracketNode | null;
}>();

const { orderedPilots, displayPilotGap, flashKind, flashRowClass } = useActiveHeatTiming(
  () => props.heat,
);

const eventTitle = computed(() => props.meta?.title ?? 'Live Race Broadcast');
const heatBadge = computed(() => formatTowerHeatBadge(props.heat, props.activeFinal));

function rowStatusText(pilot: ActivePilotProgress): string {
  if (pilot.finished) {
    return 'FIN';
  }
  return displayPilotGap(pilot);
}

function pilotTimeText(pilot: ActivePilotProgress): string {
  return pilot.timeMs > 0 ? formatRaceTimeMs(pilot.timeMs) : '--';
}

function flashBadgeText(pilot: ActivePilotProgress): string {
  return flashKind(pilot) === 'finish' ? 'FINISH!' : '+LAP';
}
</script>

<template>
  <div class="overlay-tower-layer">
    <div
      v-if="heat.countdown !== null"
      class="overlay-countdown-pill"
      :class="{ 'is-go': heat.countdown <= 0 }"
      data-testid="overlay-countdown"
    >
      <span class="overlay-countdown-eyebrow">Race Start</span>
      <strong class="overlay-countdown-value">{{ formatCountdownLabel(heat.countdown) }}</strong>
    </div>

    <aside
      v-if="orderedPilots.length > 0 || heat.raceActive"
      class="overlay-glass overlay-tower overlay-anchor-card"
      data-testid="overlay-position-tower"
    >
      <header class="overlay-card-header">
        <div class="overlay-header-copy">
          <span class="overlay-eyebrow">{{ eventTitle }}</span>
          <div class="overlay-title-row">
            <span class="overlay-heat-pill">{{ heatBadge }}</span>
          </div>
        </div>
        <span class="badge" :class="heat.raceActive ? 'badge-live' : 'badge-amber'">
          <span v-if="heat.raceActive" class="live-dot" />
          {{ heat.raceActive ? 'LIVE' : 'GRID' }}
        </span>
      </header>

      <div
        v-if="heat.raceActive && orderedPilots.length === 0"
        class="overlay-green-flag"
        data-testid="overlay-green-flag"
      >
        GREEN FLAG · RACING
      </div>

      <TransitionGroup v-else name="row-move" tag="ul" class="overlay-tower-list">
        <li
          v-for="pilot in orderedPilots"
          :key="pilotRowKey(pilot.pilotName, pilot.uid)"
          class="overlay-tower-row"
          :class="[flashRowClass(pilot), { 'is-finished': pilot.finished }]"
          :data-lap-flash="flashKind(pilot) ?? undefined"
          :style="{ '--pilot-color': normalizePilotColor(pilot.colour) }"
        >
          <span class="rank-pill overlay-rank-pill" :class="podiumRankClass(pilot.position)">
            P{{ pilot.position }}
          </span>
          <div class="overlay-pilot-name-wrap">
            <span class="overlay-pilot-name">{{ pilot.pilotName }}</span>
            <span
              v-if="flashKind(pilot) !== null"
              class="lap-pop-badge"
              :class="{ 'is-finish': flashKind(pilot) === 'finish' }"
            >
              {{ flashBadgeText(pilot) }}
            </span>
          </div>
          <span class="overlay-lap-tag num-inline">L{{ pilot.lap }}</span>
          <span class="overlay-time-tag num">{{ pilotTimeText(pilot) }}</span>
          <span
            class="overlay-gap-tag num"
            :class="{ 'is-leader': pilot.position === 1 && !pilot.finished, 'is-fin': pilot.finished }"
          >
            {{ rowStatusText(pilot) }}
          </span>
        </li>
      </TransitionGroup>
    </aside>
  </div>
</template>
