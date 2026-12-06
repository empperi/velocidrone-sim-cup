<script setup lang="ts">
import { computed } from 'vue';
import type { FinalBracketNode } from '../generated/FinalBracketNode';
import { pilotRowKey, sortBracketNodes, sortFinalStandings } from '../viewHelpers';

const props = defineProps<{
  readonly finals: readonly FinalBracketNode[];
}>();

const orderedFinals = computed(() => sortBracketNodes(props.finals));
</script>

<template>
  <section class="panel" data-testid="finals-bracket-panel">
    <div class="panel-header">
      <h2 class="panel-title">A–Z Bump-Up Finals Bracket</h2>
      <span class="badge">{{ orderedFinals.length }} Finals</span>
    </div>

    <div class="bracket-grid">
      <article v-for="node in orderedFinals" :key="node.finalIndex" class="panel">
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
          <span class="badge" :class="{ 'badge-live': node.completed }">
            {{ node.completed ? 'Locked' : 'In Progress' }}
          </span>
        </div>

        <div class="table-wrap">
          <table>
            <thead>
              <tr>
                <th>Pos</th>
                <th>Pilot</th>
                <th class="num">TT</th>
                <th>Heats</th>
                <th class="num">Pts</th>
              </tr>
            </thead>
            <TransitionGroup name="row-move" tag="tbody">
              <tr
                v-for="row in sortFinalStandings(node.standings)"
                :key="pilotRowKey(row.pilotName, row.uid)"
              >
                <td><strong>{{ row.rankInFinal }}</strong></td>
                <td>
                  <span>{{ row.pilotName }}</span>
                  <span v-if="row.advanced" class="badge badge-bump" style="margin-left: 0.4rem">
                    Bump Up
                  </span>
                  <span
                    v-else-if="row.origin === 'bumpUp'"
                    class="badge badge-amber"
                    style="margin-left: 0.4rem"
                  >
                    Promoted
                  </span>
                </td>
                <td class="num">#{{ row.timeTrialRank }}</td>
                <td class="muted">
                  {{ row.heatResults.map((hr) => (hr.dns ? 'DNS' : hr.points)).join(' / ') }}
                </td>
                <td class="num"><strong>{{ row.totalPoints }}</strong></td>
              </tr>
            </TransitionGroup>
          </table>
        </div>
      </article>
    </div>
  </section>
</template>
