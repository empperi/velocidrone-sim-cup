<script setup lang="ts">
import { computed } from 'vue';
import type { FinalBracketNode } from '../../generated/FinalBracketNode';
import type { FinalPilotStanding } from '../../generated/FinalPilotStanding';
import type { LiveEventMeta } from '../../generated/LiveEventMeta';
import { selectOverlayBracketFinals } from '../../overlay/overlayHelpers';
import {
  formatFinalLabel,
  pilotRowKey,
  podiumRankClass,
  sortBracketNodes,
  sortFinalStandings,
} from '../../viewHelpers';

type FinalCardState = 'locked' | 'active' | 'upcoming';

const props = defineProps<{
  readonly meta: LiveEventMeta | null;
  readonly finals: readonly FinalBracketNode[];
  readonly activeFinalIndex: number | null;
}>();

const eventTitle = computed(() => props.meta?.title ?? 'Live Race Broadcast');
const orderedFinals = computed(() => sortBracketNodes(props.finals));
const visibleFinals = computed(() =>
  selectOverlayBracketFinals(props.finals, props.activeFinalIndex),
);

function finalShortLetter(node: FinalBracketNode): string {
  const label = node.label.trim();
  const dashIdx = label.indexOf('-');
  if (dashIdx > 0) {
    return label.slice(0, dashIdx);
  }
  return formatFinalLabel(node.finalIndex).replace(/-Final$/, '');
}

const finalsRangeBadge = computed((): string => {
  const total = orderedFinals.value.length;
  const visible = visibleFinals.value;
  const first = visible[0];
  const last = visible[visible.length - 1];
  if (first === undefined || last === undefined || visible.length >= total) {
    return `${total} Finals`;
  }
  return `${finalShortLetter(first)}–${finalShortLetter(last)} · ${visible.length}/${total} Finals`;
});
const cardHeadline = computed(() => {
  const phase = props.meta?.phase;
  if (phase === 'eventCompleted') {
    return 'EVENT COMPLETE · FINAL BRACKET';
  }
  if (phase === 'bracketPreview') {
    return 'BRACKET SEEDING PREVIEW';
  }
  return 'FINALS & PROGRESSION';
});

function finalState(node: FinalBracketNode): FinalCardState {
  if (node.completed) {
    return 'locked';
  }
  if (props.activeFinalIndex === node.finalIndex) {
    return 'active';
  }
  return 'upcoming';
}

function nodeBadgeText(node: FinalBracketNode): string {
  const state = finalState(node);
  if (state === 'locked') {
    return 'Locked';
  }
  if (state === 'active') {
    const nextHeat = Math.min(node.heatsCompleted + 1, node.heatsTotal);
    return `UP NEXT · HEAT ${nextHeat}/${node.heatsTotal}`;
  }
  return 'Upcoming';
}

function isRowAdvancing(node: FinalBracketNode, row: FinalPilotStanding, idx: number): boolean {
  if (row.advanced) {
    return true;
  }
  return !node.completed && node.advanceCount > 0 && idx < node.advanceCount;
}

function showCutline(node: FinalBracketNode, idx: number): boolean {
  return (
    node.advanceCount > 0 &&
    idx + 1 === node.advanceCount &&
    idx + 1 < node.standings.length
  );
}
</script>

<template>
  <div class="overlay-center-slot">
    <section class="overlay-glass overlay-center-card overlay-bracket-card" data-testid="overlay-bracket-card">
      <header class="overlay-card-header">
        <div class="overlay-header-copy">
          <span class="overlay-eyebrow">{{ eventTitle }}</span>
          <h2 class="overlay-card-title">{{ cardHeadline }}</h2>
        </div>
        <span class="badge badge-active" data-testid="overlay-bracket-window">
          {{ finalsRangeBadge }}
        </span>
      </header>

      <div class="overlay-bracket-grid">
        <article
          v-for="node in visibleFinals"
          :key="node.finalIndex"
          class="overlay-bracket-node"
          :class="{
            'is-active-final': finalState(node) === 'active',
            'is-locked-final': finalState(node) === 'locked',
          }"
          :data-final-state="finalState(node)"
        >
          <div class="overlay-bracket-node-header">
            <div>
              <h3 class="overlay-node-title">{{ node.label }}</h3>
              <span class="muted">Heats {{ node.heatsCompleted }}/{{ node.heatsTotal }}</span>
            </div>
            <span
              class="badge"
              :class="{
                'badge-active': finalState(node) === 'active',
                'badge-live': finalState(node) === 'locked',
                'badge-upcoming': finalState(node) === 'upcoming',
              }"
            >
              <span v-if="finalState(node) === 'active'" class="live-dot" />
              {{ nodeBadgeText(node) }}
            </span>
          </div>

          <div class="overlay-staging-list">
            <div
              v-for="(row, idx) in sortFinalStandings(node.standings)"
              :key="pilotRowKey(row.pilotName, row.uid)"
              class="overlay-staging-item"
            >
              <div
                class="overlay-staging-row"
                :class="{ 'is-advancing': isRowAdvancing(node, row, idx) }"
              >
                <span class="rank-pill overlay-rank-pill" :class="podiumRankClass(row.rankInFinal)">
                  {{ row.rankInFinal }}
                </span>
                <span class="overlay-pilot-name">{{ row.pilotName }}</span>
                <span v-if="row.advanced" class="badge badge-bump">↑ Bump</span>
                <span v-else-if="row.origin === 'bumpUp'" class="badge badge-amber">PROMOTED</span>
                <span v-else class="badge overlay-seed-badge">TT #{{ row.timeTrialRank }}</span>
                <div v-if="row.heatResults.length > 0" class="heat-chip-row overlay-heat-chip-row">
                  <span
                    v-for="hr in row.heatResults"
                    :key="hr.heatNumber"
                    class="heat-chip"
                    :class="{ 'is-dq': hr.dq, 'is-dns': hr.dns }"
                    :title="hr.adjustmentNote ?? undefined"
                  >
                    {{ hr.dq ? 'DQ' : hr.dns ? 'DNS' : hr.points }}
                  </span>
                </div>
                <strong class="overlay-points num-inline">{{ row.totalPoints }} pts</strong>
              </div>

              <div v-if="showCutline(node, idx)" class="bump-cutline overlay-cutline">
                <span>Top {{ node.advanceCount }} Advance ↑</span>
              </div>
            </div>
          </div>
        </article>
      </div>
    </section>
  </div>
</template>
