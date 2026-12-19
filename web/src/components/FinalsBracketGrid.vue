<script setup lang="ts">
import { computed } from 'vue';
import type { FinalBracketNode } from '../generated/FinalBracketNode';
import type { FinalPilotStanding } from '../generated/FinalPilotStanding';
import {
  pilotRowKey,
  podiumRankClass,
  sortBracketNodes,
  sortFinalStandings,
} from '../viewHelpers';

type FinalCardState = 'locked' | 'active' | 'upcoming';

const props = defineProps<{
  readonly finals: readonly FinalBracketNode[];
  readonly activeFinalIndex?: number | null | undefined;
}>();

const orderedFinals = computed(() => sortBracketNodes(props.finals));

function finalCardState(node: FinalBracketNode): FinalCardState {
  if (node.completed) {
    return 'locked';
  }
  if (props.activeFinalIndex === node.finalIndex) {
    return 'active';
  }
  return 'upcoming';
}

function finalBadgeText(node: FinalBracketNode): string {
  const state = finalCardState(node);
  if (state === 'locked') {
    return 'Locked';
  }
  if (state === 'active') {
    return 'Live Now';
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
  <section class="panel" data-testid="finals-bracket-panel">
    <div class="panel-header">
      <div class="panel-title-group">
        <h2 class="panel-title">A–Z Bump-Up Finals Bracket</h2>
        <span class="badge">{{ orderedFinals.length }} Finals</span>
      </div>
    </div>

    <div class="bracket-grid">
      <article
        v-for="node in orderedFinals"
        :key="node.finalIndex"
        class="panel bracket-card"
        :class="{
          'is-active-final': finalCardState(node) === 'active',
          'is-locked-final': finalCardState(node) === 'locked',
        }"
        :data-final-state="finalCardState(node)"
      >
        <div class="panel-header">
          <div>
            <h3 class="panel-title">{{ node.label }}</h3>
            <span class="muted">
              Heats {{ node.heatsCompleted }}/{{ node.heatsTotal }}
              <template v-if="node.advanceCount > 0">
                · Top {{ node.advanceCount }} bump up
              </template>
            </span>
          </div>
          <span
            class="badge"
            :class="{
              'badge-active': finalCardState(node) === 'active',
              'badge-live': finalCardState(node) === 'locked',
              'badge-upcoming': finalCardState(node) === 'upcoming',
            }"
          >
            <span v-if="finalCardState(node) === 'active'" class="live-dot" />
            {{ finalBadgeText(node) }}
          </span>
        </div>

        <TransitionGroup name="row-move" tag="div" class="bracket-row-list">
          <div
            v-for="(row, idx) in sortFinalStandings(node.standings)"
            :key="pilotRowKey(row.pilotName, row.uid)"
            class="bracket-row-item"
          >
            <div
              class="bracket-pilot-row"
              :class="{ 'is-advancing': isRowAdvancing(node, row, idx) }"
            >
              <div class="bracket-pilot-main">
                <span class="rank-pill" :class="podiumRankClass(row.rankInFinal)">
                  {{ row.rankInFinal }}
                </span>
                <span class="bracket-pilot-name">{{ row.pilotName }}</span>
                <span v-if="row.advanced" class="badge badge-bump">↑ Bump</span>
                <span v-else-if="row.origin === 'bumpUp'" class="badge badge-amber">
                  Promoted
                </span>
              </div>

              <div class="bracket-pilot-meta">
                <div v-if="row.heatResults.length > 0" class="heat-chip-row">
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
                <span class="tt-seed-tag">TT #{{ row.timeTrialRank }}</span>
                <strong class="bracket-pts">{{ row.totalPoints }} pts</strong>
              </div>
            </div>

            <div v-if="showCutline(node, idx)" class="bump-cutline">
              <span>Top {{ node.advanceCount }} advance ↑</span>
            </div>
          </div>
        </TransitionGroup>
      </article>
    </div>
  </section>
</template>
