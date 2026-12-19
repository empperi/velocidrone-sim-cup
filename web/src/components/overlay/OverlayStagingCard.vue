<script setup lang="ts">
import { computed } from 'vue';
import type { FinalBracketNode } from '../../generated/FinalBracketNode';
import type { LiveEventMeta } from '../../generated/LiveEventMeta';
import type { TimeTrialEntry } from '../../generated/TimeTrialEntry';
import { formatHeatProgressPct } from '../../overlay/overlayHelpers';
import {
  formatTimeTrialGap,
  formatTimeTrialMetric,
  pilotRowKey,
  podiumRankClass,
  sortFinalStandings,
  sortTimeTrialEntries,
  timeTrialTierBadge,
} from '../../viewHelpers';

const props = defineProps<{
  readonly variant: 'final' | 'tt';
  readonly meta: LiveEventMeta | null;
  readonly finalNode: FinalBracketNode | null;
  readonly timeTrials: readonly TimeTrialEntry[];
}>();

const eventTitle = computed(() => props.meta?.title ?? 'Live Race Broadcast');
const orderedStandings = computed(() =>
  props.finalNode !== null ? sortFinalStandings(props.finalNode.standings) : [],
);
const topTenTimeTrials = computed(() => sortTimeTrialEntries(props.timeTrials).slice(0, 10));
const ttLeader = computed(() => topTenTimeTrials.value[0]);

const finalHeaderLabel = computed(() => {
  if (props.finalNode?.completed || props.meta?.phase === 'eventCompleted') {
    return 'FINAL STANDINGS';
  }
  return 'UP NEXT · CALL TO GRID';
});

function showCutline(idx: number): boolean {
  const node = props.finalNode;
  if (node === null) {
    return false;
  }
  return (
    node.advanceCount > 0 &&
    idx + 1 === node.advanceCount &&
    idx + 1 < orderedStandings.value.length
  );
}
</script>

<template>
  <div class="overlay-center-slot">
    <aside class="overlay-glass overlay-center-card overlay-staging-card" data-testid="overlay-staging-card">
      <template v-if="variant === 'final' && finalNode !== null">
        <header class="overlay-card-header">
          <div class="overlay-header-copy">
            <span class="overlay-eyebrow">{{ eventTitle }}</span>
            <h2 class="overlay-card-title">{{ finalHeaderLabel }}</h2>
          </div>
          <span class="badge badge-active">{{ finalNode.label }}</span>
        </header>

        <div class="overlay-progress-strip">
          <div class="overlay-progress-meta">
            <span class="muted">Heats {{ finalNode.heatsCompleted }}/{{ finalNode.heatsTotal }}</span>
            <span v-if="finalNode.advanceCount > 0" class="overlay-advance-note">
              Top {{ finalNode.advanceCount }} Advance
            </span>
          </div>
          <div class="progress-track">
            <div class="progress-fill" :style="{ width: `${formatHeatProgressPct(finalNode)}%` }" />
          </div>
        </div>

        <div class="overlay-staging-list">
          <div
            v-for="(pilot, idx) in orderedStandings"
            :key="pilotRowKey(pilot.pilotName, pilot.uid)"
            class="overlay-staging-item"
          >
            <div
              class="overlay-staging-row"
              :class="{ 'is-advancing': finalNode.advanceCount > 0 && idx < finalNode.advanceCount }"
            >
              <span class="rank-pill overlay-rank-pill" :class="podiumRankClass(pilot.rankInFinal)">
                #{{ pilot.rankInFinal }}
              </span>
              <span class="overlay-pilot-name">{{ pilot.pilotName }}</span>
              <span v-if="pilot.origin === 'bumpUp'" class="badge badge-amber">PROMOTED</span>
              <span v-else class="badge overlay-seed-badge">TT #{{ pilot.timeTrialRank }}</span>
              <div v-if="pilot.heatResults.length > 0" class="heat-chip-row overlay-heat-chip-row">
                <span
                  v-for="hr in pilot.heatResults"
                  :key="hr.heatNumber"
                  class="heat-chip"
                  :class="{ 'is-dq': hr.dq, 'is-dns': hr.dns }"
                  :title="hr.adjustmentNote ?? undefined"
                >
                  {{ hr.dq ? 'DQ' : hr.dns ? 'DNS' : hr.points }}
                </span>
              </div>
              <strong class="overlay-points num-inline">{{ pilot.totalPoints }} pts</strong>
            </div>

            <div v-if="showCutline(idx)" class="bump-cutline overlay-cutline">
              <span>Top {{ finalNode.advanceCount }} Advance ↑</span>
            </div>
          </div>
        </div>
      </template>

      <template v-else>
        <header class="overlay-card-header">
          <div class="overlay-header-copy">
            <span class="overlay-eyebrow">{{ eventTitle }}</span>
            <h2 class="overlay-card-title">TIME TRIALS · TOP 10</h2>
          </div>
          <span class="badge badge-live">{{ timeTrials.length }} Pilots</span>
        </header>

        <div class="overlay-staging-list">
          <div
            v-for="entry in topTenTimeTrials"
            :key="pilotRowKey(entry.pilotName, entry.uid)"
            class="overlay-staging-row"
          >
            <span class="rank-pill overlay-rank-pill" :class="podiumRankClass(entry.rank)">
              #{{ entry.rank }}
            </span>
            <span class="overlay-pilot-name">{{ entry.pilotName }}</span>
            <span class="badge badge-tier">{{ timeTrialTierBadge(entry.metric) }}</span>
            <span class="overlay-tt-metric num-inline">{{ formatTimeTrialMetric(entry.metric) }}</span>
            <span class="overlay-tt-gap num muted">{{ formatTimeTrialGap(ttLeader, entry) }}</span>
          </div>
        </div>
      </template>
    </aside>
  </div>
</template>
