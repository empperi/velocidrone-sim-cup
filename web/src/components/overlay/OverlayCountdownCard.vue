<script setup lang="ts">
import { computed } from 'vue';
import type { FinalBracketNode } from '../../generated/FinalBracketNode';
import type { LiveActiveHeat } from '../../generated/LiveActiveHeat';
import type { LiveEventMeta } from '../../generated/LiveEventMeta';
import { formatTowerHeatBadge } from '../../overlay/overlayHelpers';
import { pilotRowKey, sortFinalStandings } from '../../viewHelpers';

const props = defineProps<{
  heat: LiveActiveHeat;
  meta: LiveEventMeta | null;
  activeFinal: FinalBracketNode | null;
}>();

const eventTitle = computed(() => props.meta?.title ?? 'Live Race Broadcast');
const heatBadge = computed(() => formatTowerHeatBadge(props.heat, props.activeFinal));
const trackLabel = computed(() => props.meta?.trackName ?? '');
const countdownLabel = computed(() =>
  props.heat.countdown !== null ? String(props.heat.countdown) : 'GO',
);
const gridPilots = computed(() =>
  props.activeFinal !== null ? sortFinalStandings(props.activeFinal.standings) : [],
);
</script>

<template>
  <div class="overlay-center-slot">
    <section
      class="overlay-glass overlay-center-card overlay-countdown-card"
      data-testid="overlay-countdown-card"
    >
      <header class="overlay-card-header">
        <div class="overlay-header-copy">
          <span class="overlay-eyebrow">{{ eventTitle }}</span>
          <h2 class="overlay-card-title">{{ heatBadge }}</h2>
        </div>
        <span class="badge badge-warn">RACE START</span>
      </header>

      <div class="overlay-countdown-body">
        <span v-if="trackLabel" class="overlay-countdown-track">{{ trackLabel }}</span>
        <div class="overlay-countdown-big num" data-testid="overlay-countdown">
          {{ countdownLabel }}
        </div>
        <span class="overlay-countdown-sub">STARTING GRID · STANDBY</span>
      </div>

      <ul v-if="gridPilots.length > 0" class="overlay-grid-chips">
        <li
          v-for="pilot in gridPilots"
          :key="pilotRowKey(pilot.pilotName, pilot.uid)"
          class="overlay-grid-chip"
        >
          <span class="overlay-grid-seed num">#{{ pilot.timeTrialRank }}</span>
          <span class="overlay-grid-name">{{ pilot.pilotName }}</span>
        </li>
      </ul>
    </section>
  </div>
</template>
