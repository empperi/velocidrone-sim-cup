<script setup lang="ts">
import { computed } from 'vue';
import { cupDatasets, type CupDataset } from 'virtual:cup-data';
import type { CupPilotStanding, PilotRaceBreakdown } from '../cup-aggregator/aggregate';

const props = defineProps<{
  readonly dataset?: CupDataset | undefined;
}>();

const activeDataset = computed<CupDataset | null>(() => props.dataset ?? cupDatasets[0] ?? null);

function findPilotRace(pilot: CupPilotStanding, raceSlug: string): PilotRaceBreakdown | null {
  return pilot.raceResults.find((row) => row.raceSlug === raceSlug) ?? null;
}
</script>

<template>
  <div v-if="activeDataset !== null" data-testid="cup-standings-view">
    <section class="panel">
      <div class="panel-header">
        <div>
          <h1 class="page-title">{{ activeDataset.summary.config.title }}</h1>
          <div class="muted">
            {{ activeDataset.summary.races.length }} Completed Rounds ·
            Drop Worst {{ activeDataset.summary.config.dropWorstNRaces }} ·
            TT #1 Bonus +{{ activeDataset.summary.config.timeTrialFirstBonus }} ·
            Participation Floor {{ activeDataset.summary.config.participationPoints }}
          </div>
        </div>
        <span class="badge badge-live">Static Build</span>
      </div>

      <div class="race-pill-row">
        <RouterLink
          v-for="race in activeDataset.summary.races"
          :key="race.raceSlug"
          :to="`/races/${race.raceSlug}`"
          class="race-pill"
        >
          {{ race.result.event.title }} →
        </RouterLink>
      </div>
    </section>

    <section class="panel">
      <div class="panel-header">
        <h2 class="panel-title">Season Cup Standings</h2>
        <span class="badge">{{ activeDataset.summary.standings.length }} Pilots</span>
      </div>

      <div class="table-wrap">
        <table>
          <thead>
            <tr>
              <th>Pos</th>
              <th>Pilot</th>
              <th
                v-for="race in activeDataset.summary.races"
                :key="race.raceSlug"
                class="num"
              >
                <RouterLink :to="`/races/${race.raceSlug}`">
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
              <td><strong>#{{ pilot.rank }}</strong></td>
              <td><strong>{{ pilot.pilotName }}</strong></td>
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

  <section v-else class="panel offline-card">
    <h1 class="page-title">No Cup Data Found</h1>
    <p class="muted">Add a cup configuration under data/cups/ to generate static standings.</p>
  </section>
</template>
