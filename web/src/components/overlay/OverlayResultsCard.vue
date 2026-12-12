<script setup lang="ts">
import { computed, onScopeDispose, ref, watch } from 'vue';
import { formatRaceTimeMs } from '../../clock';
import type { FinalBracketNode } from '../../generated/FinalBracketNode';
import type { LiveEventMeta } from '../../generated/LiveEventMeta';
import type { TimeTrialEntry } from '../../generated/TimeTrialEntry';
import {
  computeOverlayPageCount,
  OVERLAY_RESULTS_PAGE_INTERVAL_MS,
  sliceOverlayPage,
} from '../../overlay/overlayHelpers';
import {
  computeFinalRaceStandings,
  formatTimeTrialSingleLap,
  formatTimeTrialThreeLap,
  pilotRowKey,
  podiumRankClass,
  sortTimeTrialEntries,
} from '../../viewHelpers';

const props = defineProps<{
  readonly meta: LiveEventMeta | null;
  readonly finals: readonly FinalBracketNode[];
  readonly timeTrials: readonly TimeTrialEntry[];
}>();

const eventTitle = computed(() => props.meta?.title ?? 'Live Race Broadcast');
const trackName = computed(() => props.meta?.trackName ?? null);
const summary = computed(() => computeFinalRaceStandings(props.finals));
const orderedTimeTrials = computed(() => sortTimeTrialEntries(props.timeTrials));

const currentPage = ref(0);
const totalPages = computed(() =>
  computeOverlayPageCount(summary.value.rows.length, orderedTimeTrials.value.length),
);
const racePage = computed(() => sliceOverlayPage(summary.value.rows, currentPage.value));
const ttPage = computed(() => sliceOverlayPage(orderedTimeTrials.value, currentPage.value));

const raceSubtitle = computed((): string => {
  const page = racePage.value;
  if (page.pageCount <= 1) {
    return 'Final Points & Best Race Lap';
  }
  return `#${page.rangeStart}–#${page.rangeEnd} of ${summary.value.rows.length}`;
});

const ttSubtitle = computed((): string => {
  const page = ttPage.value;
  if (page.pageCount <= 1) {
    return '3-Lap & Single';
  }
  return `#${page.rangeStart}–#${page.rangeEnd} of ${orderedTimeTrials.value.length}`;
});

let rotationTimer: ReturnType<typeof setInterval> | null = null;

function stopRotation(): void {
  if (rotationTimer !== null) {
    clearInterval(rotationTimer);
    rotationTimer = null;
  }
}

function advancePage(): void {
  currentPage.value = (currentPage.value + 1) % totalPages.value;
}

watch(
  totalPages,
  (nextTotal) => {
    stopRotation();
    if (currentPage.value >= nextTotal) {
      currentPage.value = 0;
    }
    if (nextTotal > 1) {
      rotationTimer = setInterval(advancePage, OVERLAY_RESULTS_PAGE_INTERVAL_MS);
    }
  },
  { immediate: true },
);

onScopeDispose(stopRotation);
</script>

<template>
  <div class="overlay-center-slot">
    <section
      class="overlay-glass overlay-center-card overlay-results-card"
      data-testid="overlay-results-card"
    >
      <header class="overlay-card-header">
        <div class="overlay-header-copy">
          <span class="overlay-eyebrow">
            {{ eventTitle }}<template v-if="trackName !== null"> · {{ trackName }}</template>
          </span>
          <h2 class="overlay-card-title">FINAL RACE STANDINGS</h2>
        </div>

        <div class="badge-group">
          <span
            v-if="summary.fastestRaceLapMs !== null && summary.fastestLapHolder !== null"
            class="badge badge-fastest-lap"
            data-testid="overlay-fastest-lap-callout"
          >
            <span class="fastest-lap-badge">FL</span>
            {{ summary.fastestLapHolder }} · {{ formatRaceTimeMs(summary.fastestRaceLapMs) }}
          </span>
          <span class="badge badge-live">{{ summary.rows.length }} Pilots</span>
          <span
            v-if="totalPages > 1"
            class="badge badge-active"
            data-testid="overlay-results-page"
          >
            Page {{ currentPage + 1 }}/{{ totalPages }}
          </span>
        </div>
      </header>

      <div class="overlay-results-split">
        <div class="overlay-results-primary">
          <div class="overlay-results-section-head">
            <h3 class="overlay-node-title">Race Classification</h3>
            <span class="muted">{{ raceSubtitle }}</span>
          </div>

          <Transition name="overlay-fade" mode="out-in">
            <div :key="racePage.pageIndex" class="table-wrap">
              <table class="overlay-results-table">
                <thead>
                  <tr>
                    <th>#</th>
                    <th>Pilot</th>
                    <th>Final</th>
                    <th class="num">Pts</th>
                    <th class="num">Best Lap</th>
                  </tr>
                </thead>
                <tbody>
                  <tr
                    v-for="row in racePage.items"
                    :key="pilotRowKey(row.pilotName, row.uid)"
                    :class="{ 'is-fastest-lap': row.isFastestRaceLap }"
                    :data-fastest-lap="row.isFastestRaceLap ? 'true' : undefined"
                  >
                    <td>
                      <span class="rank-pill overlay-rank-pill" :class="podiumRankClass(row.overallRank)">
                        #{{ row.overallRank }}
                      </span>
                    </td>
                    <td>
                      <strong class="overlay-pilot-name">{{ row.pilotName }}</strong>
                    </td>
                    <td>
                      <span class="badge overlay-seed-badge">{{ row.finalLabel }}</span>
                    </td>
                    <td class="num">
                      <strong>{{ row.finalPoints }}</strong>
                    </td>
                    <td class="num">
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
          </Transition>
        </div>

        <aside class="overlay-results-secondary" data-testid="overlay-results-tt">
          <div class="overlay-results-section-head">
            <h3 class="overlay-node-title">Time Trials</h3>
            <span class="muted">{{ ttSubtitle }}</span>
          </div>

          <Transition name="overlay-fade" mode="out-in">
            <div v-if="orderedTimeTrials.length > 0" :key="ttPage.pageIndex" class="table-wrap">
              <table class="overlay-results-table overlay-results-tt-table">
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
                    v-for="entry in ttPage.items"
                    :key="pilotRowKey(entry.pilotName, entry.uid)"
                  >
                    <td>
                      <span class="rank-pill overlay-rank-pill" :class="podiumRankClass(entry.rank)">
                        #{{ entry.rank }}
                      </span>
                    </td>
                    <td>
                      <strong class="overlay-pilot-name">{{ entry.pilotName }}</strong>
                    </td>
                    <td class="num">{{ formatTimeTrialThreeLap(entry) }}</td>
                    <td class="num">{{ formatTimeTrialSingleLap(entry) }}</td>
                  </tr>
                </tbody>
              </table>
            </div>
            <p v-else key="empty" class="muted">No Time Trial qualifying data.</p>
          </Transition>
        </aside>
      </div>

      <footer v-if="totalPages > 1" class="overlay-results-pager" aria-hidden="true">
        <span
          v-for="pageNumber in totalPages"
          :key="pageNumber"
          class="overlay-results-dot"
          :class="{ 'is-active': pageNumber - 1 === currentPage }"
        />
      </footer>
    </section>
  </div>
</template>
