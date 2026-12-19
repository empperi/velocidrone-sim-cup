<script setup lang="ts">
import { computed } from 'vue';
import { formatRaceTimeMs } from '../clock';
import FinalsBracketGrid from '../components/FinalsBracketGrid.vue';
import TimeTrialTable from '../components/TimeTrialTable.vue';
import { useCupData } from '../composables/useCupData';
import type { RaceArchiveEntry } from '../cup-aggregator/aggregate';
import {
  computeFinalRaceStandings,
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

const standingsSummary = computed(() =>
  raceEntry.value !== null
    ? computeFinalRaceStandings(raceEntry.value.result.finals, raceEntry.value.result.overallStandings)
    : null,
);

const fastestLapCallout = computed<string | null>(() => {
  const summary = standingsSummary.value;
  if (summary === null || summary.fastestRaceLapMs === null || summary.fastestLapHolder === null) {
    return null;
  }
  return `${summary.fastestLapHolder} · ${formatRaceTimeMs(summary.fastestRaceLapMs)}`;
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
          <div class="panel-title-group">
            <h2 class="panel-title">Overall Event Classification</h2>
            <span
              v-if="fastestLapCallout !== null"
              class="badge badge-fastest-lap"
              data-testid="race-detail-fastest-lap"
            >
              <span class="fastest-lap-badge">FL</span>
              {{ fastestLapCallout }}
            </span>
          </div>
          <span class="badge badge-live">Final Result</span>
        </div>

        <div class="table-wrap">
          <table class="responsive-card-table responsive-overall-table">
            <thead>
              <tr>
                <th>Overall</th>
                <th>Pilot</th>
                <th class="num">TT Rank</th>
                <th>Highest Final</th>
                <th class="num">Final Pts</th>
                <th class="num">Best Race Lap</th>
              </tr>
            </thead>
            <tbody>
              <tr
                v-for="row in standingsSummary?.rows ?? []"
                :key="pilotRowKey(row.pilotName, row.uid)"
                :class="{ 'is-fastest-lap': row.isFastestRaceLap }"
                :data-fastest-lap="row.isFastestRaceLap ? 'true' : undefined"
              >
                <td class="card-pos">
                  <span class="rank-pill" :class="podiumRankClass(row.overallRank)">
                    #{{ row.overallRank }}
                  </span>
                </td>
                <td class="card-pilot"><strong>{{ row.pilotName }}</strong></td>
                <td class="num card-metric" data-label="TT Rank">#{{ row.timeTrialRank }}</td>
                <td class="card-status">{{ row.finalLabel }}</td>
                <td class="num card-metric" data-label="Final Pts"><strong>{{ row.finalPoints }}</strong></td>
                <td class="num card-metric" data-label="Best Race Lap">
                  <span class="fastest-lap-cell">
                    <span v-if="row.isFastestRaceLap" class="fastest-lap-badge">FL</span>
                    <span>
                      {{ row.bestRaceLapMs !== null ? formatRaceTimeMs(row.bestRaceLapMs) : '--' }}
                    </span>
                  </span>
                </td>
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
