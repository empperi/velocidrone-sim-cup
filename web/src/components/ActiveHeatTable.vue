<script setup lang="ts">
import { computed } from 'vue';
import { formatRaceTimeMs } from '../clock';
import { useActiveHeatTiming } from '../composables/useActiveHeatTiming';
import type { LiveActiveHeat } from '../generated/LiveActiveHeat';
import {
  formatEventPhase,
  formatFinalLabel,
  normalizePilotColor,
  pilotRowKey,
  podiumRankClass,
} from '../viewHelpers';

const props = defineProps<{
  readonly heat: LiveActiveHeat;
}>();

const heatHeading = computed(
  () => `${formatFinalLabel(props.heat.finalIndex)} · Heat ${props.heat.heatNumber}`,
);

const { orderedPilots, displayPilotGap, flashKind, flashRowClass } = useActiveHeatTiming(
  () => props.heat,
);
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
      <table class="heat-table responsive-card-table responsive-heat-table">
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
            <td class="card-pos">
              <span class="rank-pill" :class="podiumRankClass(pilot.position)">
                P{{ pilot.position }}
              </span>
            </td>
            <td class="card-pilot">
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
            <td class="num card-metric" data-label="Lap"><strong>{{ pilot.lap }}</strong></td>
            <td class="num card-metric" data-label="Gate">{{ pilot.gate }}</td>
            <td class="num card-metric" data-label="Time">{{ formatRaceTimeMs(pilot.timeMs) }}</td>
            <td class="num muted card-metric" data-label="Gap">{{ displayPilotGap(pilot) }}</td>
            <td class="card-status">
              <span v-if="pilot.finished" class="badge badge-bump">Finished</span>
              <span v-else class="badge badge-flying">Flying</span>
            </td>
          </tr>
        </TransitionGroup>
      </table>
    </div>
  </section>
</template>
