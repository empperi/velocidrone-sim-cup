<script setup lang="ts">
import { computed } from 'vue';
import FinalsBracketGrid from '../components/FinalsBracketGrid.vue';
import TimeTrialTable from '../components/TimeTrialTable.vue';
import { useCupData } from '../composables/useCupData';
import type { RaceArchiveEntry } from '../cup-aggregator/aggregate';
import {
  formatFinalLabel,
  pilotRowKey,
  podiumRankClass,
  resolveCupRaceEntry,
} from '../viewHelpers';

const props = defineProps<{
  readonly raceSlug: string;
  readonly cupId?: string | undefined;
  readonly races?: readonly RaceArchiveEntry[] | undefined;
}>();

const cupData = useCupData();

const raceEntry = computed<RaceArchiveEntry | null>(() => {
  if (props.races !== undefined) {
    return props.races.find((entry) => entry.raceSlug === props.raceSlug) ?? null;
  }
  return resolveCupRaceEntry(cupData.datasets.value, props.raceSlug, props.cupId);
});
</script>

<template>
  <div v-if="raceEntry !== null" data-testid="race-detail-view">
    <section class="panel panel-header-card">
      <div class="panel-header">
        <div>
          <h1 class="page-title">{{ raceEntry.result.event.title }}</h1>
          <div class="muted">
            Track: {{ raceEntry.result.event.trackName }} ·
            {{ raceEntry.result.overallStandings.length }} Pilots ·
            {{ raceEntry.result.finals.length }} Finals
          </div>
        </div>
        <RouterLink to="/" class="badge">← Cup Standings</RouterLink>
      </div>
    </section>

    <div class="race-detail-split">
      <section class="panel">
        <div class="panel-header">
          <h2 class="panel-title">Overall Event Classification</h2>
          <span class="badge badge-live">Final Result</span>
        </div>

        <div class="table-wrap">
          <table>
            <thead>
              <tr>
                <th>Overall</th>
                <th>Pilot</th>
                <th class="num">TT Rank</th>
                <th>Highest Final</th>
                <th class="num">Final Pts</th>
              </tr>
            </thead>
            <tbody>
              <tr
                v-for="row in raceEntry.result.overallStandings"
                :key="pilotRowKey(row.pilotName, row.uid)"
              >
                <td>
                  <span class="rank-pill" :class="podiumRankClass(row.overallRank)">
                    #{{ row.overallRank }}
                  </span>
                </td>
                <td><strong>{{ row.pilotName }}</strong></td>
                <td class="num">#{{ row.timeTrialRank }}</td>
                <td>{{ formatFinalLabel(row.finalReached) }}</td>
                <td class="num"><strong>{{ row.finalPoints }}</strong></td>
              </tr>
            </tbody>
          </table>
        </div>
      </section>

      <TimeTrialTable :entries="raceEntry.result.timeTrials" />
    </div>

    <FinalsBracketGrid :finals="raceEntry.result.finals" />
  </div>

  <section v-else class="panel offline-card" data-testid="race-not-found">
    <h1 class="page-title">Race Not Found</h1>
    <p class="muted">No archived event matches slug "{{ raceSlug }}".</p>
    <RouterLink to="/" class="cta-button">Return to Cup Standings</RouterLink>
  </section>
</template>
