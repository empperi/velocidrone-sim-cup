<script setup lang="ts">
import { computed } from 'vue';
import { formatRaceTimeMs } from '../clock';
import type { LiveActiveHeat } from '../generated/LiveActiveHeat';
import { formatEventPhase, formatFinalLabel, pilotRowKey, sortActivePilots } from '../viewHelpers';

const props = defineProps<{
  readonly heat: LiveActiveHeat;
}>();

const orderedPilots = computed(() => sortActivePilots(props.heat.pilots));
const heatHeading = computed(() => `${formatFinalLabel(props.heat.finalIndex)} · Heat ${props.heat.heatNumber}`);
</script>

<template>
  <section class="panel" data-testid="active-heat-panel">
    <div class="panel-header">
      <div>
        <h2 class="panel-title">{{ heatHeading }}</h2>
        <span class="muted">{{ formatEventPhase(heat.phase) }}</span>
      </div>
      <div>
        <span v-if="heat.countdown !== null" class="badge badge-amber">
          Countdown {{ heat.countdown }}
        </span>
        <span v-else-if="heat.raceActive" class="badge badge-live">
          Race Active
        </span>
        <span v-else class="badge">
          Staged
        </span>
      </div>
    </div>

    <div class="table-wrap">
      <table>
        <thead>
          <tr>
            <th>Pos</th>
            <th>Pilot</th>
            <th class="num">Lap</th>
            <th class="num">Gate</th>
            <th class="num">Time</th>
            <th>Status</th>
          </tr>
        </thead>
        <TransitionGroup name="row-move" tag="tbody">
          <tr v-for="pilot in orderedPilots" :key="pilotRowKey(pilot.pilotName, pilot.uid)">
            <td><strong>P{{ pilot.position }}</strong></td>
            <td>
              <div class="pilot-cell">
                <span class="pilot-swatch" :style="{ backgroundColor: pilot.colour }" />
                <span>{{ pilot.pilotName }}</span>
              </div>
            </td>
            <td class="num">{{ pilot.lap }}</td>
            <td class="num">{{ pilot.gate }}</td>
            <td class="num">{{ formatRaceTimeMs(pilot.timeMs) }}</td>
            <td>
              <span v-if="pilot.finished" class="badge badge-bump">Finished</span>
              <span v-else class="muted">Flying</span>
            </td>
          </tr>
        </TransitionGroup>
      </table>
    </div>
  </section>
</template>
