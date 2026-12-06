<script setup lang="ts">
import { computed } from 'vue';
import { formatRaceTimeMs } from '../clock';
import type { TimeTrialEntry } from '../generated/TimeTrialEntry';
import { formatTimeTrialMetric, pilotRowKey, sortTimeTrialEntries } from '../viewHelpers';

const props = defineProps<{
  readonly entries: readonly TimeTrialEntry[];
}>();

const orderedEntries = computed(() => sortTimeTrialEntries(props.entries));
</script>

<template>
  <section class="panel" data-testid="time-trial-panel">
    <div class="panel-header">
      <h2 class="panel-title">Time Trials Qualifying</h2>
      <span class="badge">{{ orderedEntries.length }} Pilots</span>
    </div>

    <div class="table-wrap">
      <table>
        <thead>
          <tr>
            <th>Rank</th>
            <th>Pilot</th>
            <th>Qualifying Metric</th>
            <th class="num">Best Lap</th>
            <th class="num">Runs</th>
          </tr>
        </thead>
        <TransitionGroup name="row-move" tag="tbody">
          <tr v-for="entry in orderedEntries" :key="pilotRowKey(entry.pilotName, entry.uid)">
            <td><strong>#{{ entry.rank }}</strong></td>
            <td>{{ entry.pilotName }}</td>
            <td>{{ formatTimeTrialMetric(entry.metric) }}</td>
            <td class="num">
              {{ entry.bestLapMs !== null ? formatRaceTimeMs(entry.bestLapMs) : '--' }}
            </td>
            <td class="num">{{ entry.runsCount }}</td>
          </tr>
        </TransitionGroup>
      </table>
    </div>
  </section>
</template>
