<script setup lang="ts">
import { computed, ref } from 'vue';
import { formatRaceTimeMs } from '../clock';
import type { TimeTrialEntry } from '../generated/TimeTrialEntry';
import {
  formatTimeTrialGap,
  formatTimeTrialMetric,
  pilotRowKey,
  podiumRankClass,
  sortTimeTrialEntries,
  timeTrialTierBadge,
} from '../viewHelpers';

const props = defineProps<{
  readonly entries: readonly TimeTrialEntry[];
  readonly collapsible?: boolean | undefined;
  readonly defaultCollapsed?: boolean | undefined;
}>();

const userCollapsed = ref<boolean>(Boolean(props.defaultCollapsed));
const isCollapsed = computed(() => Boolean(props.collapsible) && userCollapsed.value);
const orderedEntries = computed(() => sortTimeTrialEntries(props.entries));
const leader = computed(() => orderedEntries.value[0]);

function toggleCollapsed(): void {
  userCollapsed.value = !userCollapsed.value;
}
</script>

<template>
  <section class="panel" data-testid="time-trial-panel">
    <div class="panel-header" :class="{ 'panel-header-compact': isCollapsed }">
      <div class="panel-title-group">
        <h2 class="panel-title">Time Trials Qualifying</h2>
        <span class="badge">{{ orderedEntries.length }} Pilots</span>
      </div>
      <button
        v-if="collapsible"
        type="button"
        class="collapse-toggle"
        :aria-expanded="!isCollapsed"
        data-testid="tt-collapse-toggle"
        @click="toggleCollapsed"
      >
        {{ isCollapsed ? 'Show Qualifying' : 'Hide Qualifying' }}
      </button>
    </div>

    <div v-if="!isCollapsed" class="table-wrap">
      <table class="responsive-card-table responsive-tt-table">
        <thead>
          <tr>
            <th>Rank</th>
            <th>Pilot</th>
            <th>Tier</th>
            <th>Qualifying Time</th>
            <th class="num">Gap</th>
            <th class="num">Best Lap</th>
            <th class="num">Runs</th>
          </tr>
        </thead>
        <TransitionGroup name="row-move" tag="tbody">
          <tr v-for="entry in orderedEntries" :key="pilotRowKey(entry.pilotName, entry.uid)">
            <td class="card-pos">
              <span class="rank-pill" :class="podiumRankClass(entry.rank)">
                #{{ entry.rank }}
              </span>
            </td>
            <td class="card-pilot"><strong>{{ entry.pilotName }}</strong></td>
            <td class="card-status">
              <span class="badge badge-tier">{{ timeTrialTierBadge(entry.metric) }}</span>
            </td>
            <td class="num-inline card-metric" data-label="Qualifying">{{ formatTimeTrialMetric(entry.metric) }}</td>
            <td class="num muted card-metric" data-label="Gap">{{ formatTimeTrialGap(leader, entry) }}</td>
            <td class="num card-metric" data-label="Best Lap">
              {{ entry.bestLapMs !== null ? formatRaceTimeMs(entry.bestLapMs) : '--' }}
            </td>
            <td class="num card-metric" data-label="Runs">{{ entry.runsCount }}</td>
          </tr>
        </TransitionGroup>
      </table>
    </div>
  </section>
</template>
