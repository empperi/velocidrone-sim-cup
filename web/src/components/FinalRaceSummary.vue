<script setup lang="ts">
import { computed } from 'vue';
import { formatRaceTimeMs } from '../clock';
import type { FinalBracketNode } from '../generated/FinalBracketNode';
import type { OverallStanding } from '../generated/OverallStanding';
import type { TimeTrialEntry } from '../generated/TimeTrialEntry';
import {
  computeFinalRaceStandings,
  formatTimeTrialSingleLap,
  formatTimeTrialThreeLap,
  pilotRowKey,
  podiumRankClass,
  sortTimeTrialEntries,
} from '../viewHelpers';

const props = defineProps<{
  readonly finals: readonly FinalBracketNode[];
  readonly timeTrials: readonly TimeTrialEntry[];
  readonly overallStandings?: readonly OverallStanding[] | undefined;
}>();

const summary = computed(() =>
  computeFinalRaceStandings(props.finals, props.overallStandings),
);
const champion = computed(() => summary.value.rows[0] ?? null);
const orderedTimeTrials = computed(() => sortTimeTrialEntries(props.timeTrials));
</script>

<template>
  <div class="final-summary-grid" data-testid="final-race-summary">
    <section class="panel panel-hero final-summary-primary" data-testid="final-summary-standings">
      <div class="panel-header">
        <div class="panel-title-group">
          <h2 class="panel-title">Final Race Standings</h2>
          <span v-if="champion !== null" class="badge badge-live" data-testid="champion-pill">
            Champion · {{ champion.pilotName }}
          </span>
        </div>

        <span
          v-if="summary.fastestRaceLapMs !== null && summary.fastestLapHolder !== null"
          class="badge badge-fastest-lap"
          data-testid="fastest-race-lap-callout"
        >
          <span class="fastest-lap-badge">FL</span>
          Fastest Race Lap: {{ summary.fastestLapHolder }} ·
          {{ formatRaceTimeMs(summary.fastestRaceLapMs) }}
        </span>
      </div>

      <div class="table-wrap">
        <table class="responsive-card-table responsive-final-table">
          <thead>
            <tr>
              <th>#</th>
              <th>Pilot</th>
              <th>Final</th>
              <th class="num">Points</th>
              <th class="num">Best Race Lap</th>
            </tr>
          </thead>
          <tbody>
            <tr
              v-for="row in summary.rows"
              :key="pilotRowKey(row.pilotName, row.uid)"
              :class="{ 'is-fastest-lap': row.isFastestRaceLap }"
              :data-fastest-lap="row.isFastestRaceLap ? 'true' : undefined"
            >
              <td class="card-pos">
                <span class="rank-pill" :class="podiumRankClass(row.overallRank)">
                  #{{ row.overallRank }}
                </span>
              </td>
              <td class="card-pilot">
                <strong>{{ row.pilotName }}</strong>
              </td>
              <td class="card-status">
                <span class="badge">{{ row.finalLabel }}</span>
              </td>
              <td class="num card-metric" data-label="Points">
                <strong>{{ row.finalPoints }}</strong>
              </td>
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

    <section class="panel final-summary-secondary" data-testid="final-summary-tt">
      <div class="panel-header">
        <h2 class="panel-title">Time Trials</h2>
        <span class="badge">{{ orderedTimeTrials.length }} Pilots</span>
      </div>

      <div v-if="orderedTimeTrials.length > 0" class="table-wrap">
        <table class="final-tt-table responsive-card-table responsive-final-tt-table">
          <thead>
            <tr>
              <th>#</th>
              <th>Pilot</th>
              <th class="num">3-Lap</th>
              <th class="num">Best Lap</th>
            </tr>
          </thead>
          <tbody>
            <tr
              v-for="entry in orderedTimeTrials"
              :key="pilotRowKey(entry.pilotName, entry.uid)"
            >
              <td class="card-pos">
                <span class="rank-pill" :class="podiumRankClass(entry.rank)">
                  #{{ entry.rank }}
                </span>
              </td>
              <td class="card-pilot">
                <strong>{{ entry.pilotName }}</strong>
              </td>
              <td class="num card-metric" data-label="3-Lap">{{ formatTimeTrialThreeLap(entry) }}</td>
              <td class="num card-metric" data-label="Best Lap">{{ formatTimeTrialSingleLap(entry) }}</td>
            </tr>
          </tbody>
        </table>
      </div>
      <p v-else class="muted">No Time Trial qualifying results recorded.</p>
    </section>
  </div>
</template>
