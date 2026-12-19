<script setup lang="ts">
import { computed } from 'vue';
import type { CupDataset } from 'virtual:cup-data';
import { useCupData, type CupDataSourceStatus } from '../composables/useCupData';
import type { CupPilotStanding, PilotRaceBreakdown } from '../cup-aggregator/aggregate';
import { cupSourceBadge, podiumRankClass } from '../viewHelpers';

const props = defineProps<{
  readonly dataset?: CupDataset | undefined;
}>();

const cupData = useCupData();

const availableDatasets = computed<readonly CupDataset[]>(() =>
  props.dataset !== undefined ? [props.dataset] : cupData.datasets.value,
);

const activeDataset = computed<CupDataset | null>(
  () => props.dataset ?? cupData.activeDataset.value,
);

const sourceStatus = computed<CupDataSourceStatus>(() =>
  props.dataset !== undefined ? 'static' : cupData.status.value,
);

const sourceBadge = computed(() => cupSourceBadge(sourceStatus.value));

function findPilotRace(pilot: CupPilotStanding, raceSlug: string): PilotRaceBreakdown | null {
  return pilot.raceResults.find((row) => row.raceSlug === raceSlug) ?? null;
}

function raceLinkPath(cupId: string, raceSlug: string): string {
  return `/cups/${cupId}/races/${raceSlug}`;
}
</script>

<template>
  <div v-if="activeDataset !== null" data-testid="cup-standings-view">
    <section class="panel panel-header-card">
      <div class="panel-header">
        <div>
          <h1 class="page-title">{{ activeDataset.summary.config.title }}</h1>
          <div class="muted">Season Championship Classification</div>
        </div>
        <span class="badge" :class="sourceBadge.badgeClass">{{ sourceBadge.label }}</span>
      </div>

      <div v-if="availableDatasets.length > 1" class="cup-selector-row">
        <button
          v-for="item in availableDatasets"
          :key="item.cupId"
          type="button"
          class="cup-pill"
          :class="{ 'is-active': item.cupId === activeDataset.cupId }"
          @click="cupData.selectCup(item.cupId)"
        >
          {{ item.summary.config.title }}
        </button>
      </div>

      <div class="stat-strip">
        <div class="stat-tile">
          <span class="stat-label">Completed Rounds</span>
          <strong class="stat-value">{{ activeDataset.summary.races.length }}</strong>
        </div>
        <div class="stat-tile">
          <span class="stat-label">Ranked Pilots</span>
          <strong class="stat-value">{{ activeDataset.summary.standings.length }}</strong>
        </div>
        <div class="stat-tile">
          <span class="stat-label">Drop Policy</span>
          <strong class="stat-value">Worst {{ activeDataset.summary.config.dropWorstNRaces }}</strong>
        </div>
        <div class="stat-tile">
          <span class="stat-label">TT #1 / Floor</span>
          <strong class="stat-value">
            +{{ activeDataset.summary.config.timeTrialFirstBonus }} /
            {{ activeDataset.summary.config.participationPoints }} pts
          </strong>
        </div>
      </div>

      <div class="race-pill-row">
        <RouterLink
          v-for="race in activeDataset.summary.races"
          :key="race.raceSlug"
          :to="raceLinkPath(activeDataset.cupId, race.raceSlug)"
          class="race-pill"
        >
          <span>{{ race.result.event.title }}</span>
          <span class="race-pill-arrow">→</span>
        </RouterLink>
      </div>
    </section>

    <section class="panel">
      <div class="panel-header">
        <h2 class="panel-title">Season Cup Standings</h2>
        <span class="badge">{{ activeDataset.summary.standings.length }} Pilots</span>
      </div>

      <div class="table-wrap sticky-table-wrap">
        <table class="cup-standings-table">
          <thead>
            <tr>
              <th class="sticky-col sticky-col-pos">Pos</th>
              <th class="sticky-col sticky-col-pilot">Pilot</th>
              <th
                v-for="race in activeDataset.summary.races"
                :key="race.raceSlug"
                class="num"
              >
                <RouterLink :to="raceLinkPath(activeDataset.cupId, race.raceSlug)">
                  {{ race.result.event.eventId }}
                </RouterLink>
              </th>
              <th class="num">Races</th>
              <th class="num">Total</th>
            </tr>
          </thead>
          <TransitionGroup name="row-move" tag="tbody">
            <tr
              v-for="pilot in activeDataset.summary.standings"
              :key="pilot.pilotKey"
            >
              <td class="sticky-col sticky-col-pos">
                <span class="rank-pill" :class="podiumRankClass(pilot.rank)">
                  #{{ pilot.rank }}
                </span>
              </td>
              <td class="sticky-col sticky-col-pilot"><strong>{{ pilot.pilotName }}</strong></td>
              <td
                v-for="race in activeDataset.summary.races"
                :key="race.raceSlug"
                class="num"
              >
                <template v-if="findPilotRace(pilot, race.raceSlug) !== null">
                  <span
                    :class="{
                      'score-dropped': !findPilotRace(pilot, race.raceSlug)?.counted,
                    }"
                  >
                    {{ findPilotRace(pilot, race.raceSlug)?.totalRacePoints }}
                  </span>
                  <span
                    v-if="!findPilotRace(pilot, race.raceSlug)?.counted"
                    class="score-drop-tag"
                  >
                    (drop)
                  </span>
                </template>
                <span v-else class="muted">—</span>
              </td>
              <td class="num muted">{{ pilot.racesEntered }}</td>
              <td class="num"><strong>{{ pilot.countedPoints }}</strong></td>
            </tr>
          </TransitionGroup>
        </table>
      </div>
    </section>
  </div>

  <section
    v-else-if="sourceStatus === 'connecting'"
    class="panel offline-card"
    data-testid="cup-connecting"
  >
    <span class="badge" :class="sourceBadge.badgeClass">{{ sourceBadge.label }}</span>
    <h1 class="page-title">Loading Cup Standings</h1>
    <p class="muted">Connecting to Firebase Realtime Database…</p>
  </section>

  <section v-else class="panel offline-card" data-testid="cup-empty">
    <h1 class="page-title">No Cup Seasons Published Yet</h1>
    <p class="muted">Season standings will appear here once the first round is configured.</p>
  </section>
</template>
