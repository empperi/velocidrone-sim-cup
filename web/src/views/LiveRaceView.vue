<script setup lang="ts">
import { computed } from 'vue';
import { useDefaultRtdbUrl } from '../adapters/firebaseHostingConfig';
import type { RaceFeedAdapter } from '../adapters/types';
import { formatRaceTimeMs, type Clock } from '../clock';
import ActiveHeatTable from '../components/ActiveHeatTable.vue';
import FinalRaceSummary from '../components/FinalRaceSummary.vue';
import FinalsBracketGrid from '../components/FinalsBracketGrid.vue';
import TimeTrialTable from '../components/TimeTrialTable.vue';
import { selectLiveAdapter, useLiveRaceFeed } from '../composables/useLiveRaceFeed';
import type { EventPhase } from '../generated/EventPhase';
import type { FinalBracketNode } from '../generated/FinalBracketNode';
import {
  eventPhaseStepIndex,
  formatEventPhase,
  formatTimeTrialMetric,
  isAllFinalsCompleted,
  pilotRowKey,
  podiumRankClass,
  resolveActiveFinalIndex,
  sortBracketNodes,
  sortFinalStandings,
  sortTimeTrialEntries,
} from '../viewHelpers';

const PHASE_STEPS = [
  { step: 1, label: 'Time Trials' },
  { step: 2, label: 'Bracket' },
  { step: 3, label: 'Finals' },
  { step: 4, label: 'Results' },
] as const;

const props = defineProps<{
  readonly adapter?: RaceFeedAdapter | undefined;
  readonly clock?: Clock | undefined;
  readonly staleAfterMs?: number | undefined;
}>();

const resolvedAdapter =
  props.adapter ??
  selectLiveAdapter(
    window.location.search,
    window.location.hostname || '127.0.0.1',
    useDefaultRtdbUrl(),
  );

const { status, isStale, meta, bracket, activeHeat } = useLiveRaceFeed(resolvedAdapter, {
  clock: props.clock,
  staleAfterMs: props.staleAfterMs,
});

const phase = computed<EventPhase | null>(() => meta.value?.phase ?? activeHeat.value?.phase ?? null);
const currentStep = computed(() => eventPhaseStepIndex(phase.value));
const isHeatLive = computed<boolean>(
  () =>
    activeHeat.value !== null &&
    (activeHeat.value.raceActive ||
      activeHeat.value.countdown !== null ||
      activeHeat.value.pilots.length > 0),
);
const isFinalsPhase = computed<boolean>(
  () =>
    phase.value === 'bracketPreview' ||
    phase.value === 'finalsRunning' ||
    phase.value === 'eventCompleted',
);

const activeFinalIndex = computed<number | null>(() =>
  resolveActiveFinalIndex(activeHeat.value, bracket.value?.finals ?? [], phase.value),
);

const stagingFinalNode = computed<FinalBracketNode | null>(() => {
  const finals = bracket.value?.finals ?? [];
  if (finals.length === 0) {
    return null;
  }
  if (activeFinalIndex.value !== null) {
    return finals.find((node) => node.finalIndex === activeFinalIndex.value) ?? null;
  }
  return sortBracketNodes(finals).at(-1) ?? null;
});

const completedFinalsCount = computed(
  () => (bracket.value?.finals ?? []).filter((node) => node.completed).length,
);
const allFinalsCompleted = computed<boolean>(() => isAllFinalsCompleted(bracket.value));

const orderedTimeTrials = computed(() => sortTimeTrialEntries(bracket.value?.timeTrials ?? []));
const ttLeader = computed(() => orderedTimeTrials.value[0] ?? null);
const fastestSingleLapMs = computed<number | null>(() => {
  const laps = orderedTimeTrials.value
    .map((entry) => entry.bestLapMs)
    .filter((ms): ms is number => ms !== null);
  return laps.length > 0 ? Math.min(...laps) : null;
});

function finalProgressPct(node: FinalBracketNode): number {
  if (node.heatsTotal <= 0) {
    return 0;
  }
  return Math.min(100, Math.round((node.heatsCompleted / node.heatsTotal) * 100));
}

function stepClass(step: number): string {
  if (currentStep.value > step) {
    return 'is-done';
  }
  if (currentStep.value === step) {
    return 'is-current';
  }
  return '';
}
</script>

<template>
  <div data-testid="live-race-view">
    <section v-if="status === 'offline'" class="panel offline-card" data-testid="live-offline">
      <span class="badge badge-offline">Offline</span>
      <h1 class="page-title" style="margin-top: 0.8rem">
        Event Offline — View Latest Cup Standings
      </h1>
      <p class="muted">
        {{
          isStale
            ? 'Broadcast heartbeat timed out — waiting for Race Director to reconnect.'
            : 'No live race broadcast is currently active. Check the archived season standings below.'
        }}
      </p>
      <RouterLink to="/" class="cta-button">View Latest Cup Standings</RouterLink>
    </section>

    <section v-else-if="status === 'connecting'" class="panel offline-card" data-testid="live-connecting">
      <span class="badge badge-amber">Connecting</span>
      <h1 class="page-title" style="margin-top: 0.8rem">Connecting to Live Race Feed…</h1>
      <p class="muted">Waiting for Race Director telemetry stream.</p>
      <RouterLink to="/" class="cta-button">View Latest Cup Standings</RouterLink>
    </section>

    <template v-else>
      <section class="panel panel-header-card" data-testid="live-header">
        <div class="live-header-top">
          <div>
            <h1 class="page-title">{{ meta?.title ?? 'Live Race Event' }}</h1>
            <div class="muted">
              <template v-if="meta !== null">
                Track: {{ meta.trackName }} · {{ formatEventPhase(meta.phase) }}
              </template>
              <template v-else>
                Stream connected — awaiting event metadata
              </template>
            </div>
          </div>
          <div class="badge-group">
            <span
              v-if="allFinalsCompleted && !isHeatLive"
              class="badge badge-amber"
              data-testid="pending-commit-badge"
            >
              All Finals Complete · Pending Commit
            </span>
            <span
              v-if="status === 'reconnecting'"
              class="badge badge-amber"
              data-testid="reconnecting-badge"
            >
              Reconnecting…
            </span>
            <span v-else class="badge badge-live">
              <span class="live-dot" />
              Live
            </span>
          </div>
        </div>

        <ol class="phase-stepper" aria-label="Event phase progress">
          <li
            v-for="item in PHASE_STEPS"
            :key="item.step"
            class="phase-step"
            :class="stepClass(item.step)"
          >
            <span class="phase-step-dot">{{ item.step }}</span>
            <span class="phase-step-label">{{ item.label }}</span>
          </li>
        </ol>
      </section>

      <template v-if="isFinalsPhase">
        <ActiveHeatTable v-if="isHeatLive && activeHeat !== null" :heat="activeHeat" />

        <FinalRaceSummary
          v-else-if="allFinalsCompleted && bracket !== null"
          :finals="bracket.finals"
          :time-trials="bracket.timeTrials"
        />

        <div v-else-if="stagingFinalNode !== null" class="live-staging-deck">
          <section class="panel" data-testid="staging-lineup-panel">
            <div class="panel-header">
              <div>
                <h2 class="panel-title">
                  Up Next · {{ stagingFinalNode.label }} Heat
                  {{ Math.min(stagingFinalNode.heatsCompleted + 1, stagingFinalNode.heatsTotal) }}/{{ stagingFinalNode.heatsTotal }}
                </h2>
                <span class="muted">Expected grid lineup for the next heat</span>
              </div>
              <span class="badge badge-amber">
                {{ phase === 'bracketPreview' ? 'Bracket Preview' : 'Call to Grid' }}
              </span>
            </div>

            <div class="staging-lineup-grid">
              <div
                v-for="pilot in sortFinalStandings(stagingFinalNode.standings)"
                :key="pilotRowKey(pilot.pilotName, pilot.uid)"
                class="staging-pilot-card"
              >
                <div class="staging-pilot-head">
                  <span class="rank-pill" :class="podiumRankClass(pilot.rankInFinal)">
                    #{{ pilot.rankInFinal }}
                  </span>
                  <strong class="staging-pilot-name">{{ pilot.pilotName }}</strong>
                </div>
                <div class="staging-pilot-tags">
                  <span v-if="pilot.origin === 'bumpUp'" class="badge badge-amber">Promoted</span>
                  <span v-else class="badge">Seed #{{ pilot.timeTrialRank }}</span>
                  <span class="muted">{{ pilot.totalPoints }} pts</span>
                </div>
              </div>
            </div>
          </section>

          <section class="panel" data-testid="event-status-panel">
            <div class="panel-header">
              <div>
                <h2 class="panel-title">Event Status</h2>
                <span class="muted">{{ phase !== null ? formatEventPhase(phase) : 'Staging' }}</span>
              </div>
              <span class="badge badge-active">
                {{ completedFinalsCount }}/{{ bracket?.finals.length ?? 0 }} Finals Done
              </span>
            </div>

            <div class="status-stat-grid">
              <div class="stat-tile">
                <span class="stat-label">Active Bracket</span>
                <strong class="stat-value">{{ stagingFinalNode.label }}</strong>
              </div>
              <div class="stat-tile">
                <span class="stat-label">Advancement</span>
                <strong class="stat-value">
                  {{
                    stagingFinalNode.advanceCount > 0
                      ? `Top ${stagingFinalNode.advanceCount} Bump Up`
                      : 'Championship Final'
                  }}
                </strong>
              </div>
            </div>

            <div class="progress-block">
              <div class="progress-label-row">
                <span class="muted">{{ stagingFinalNode.label }} Heats</span>
                <strong>{{ stagingFinalNode.heatsCompleted }}/{{ stagingFinalNode.heatsTotal }}</strong>
              </div>
              <div class="progress-track">
                <div
                  class="progress-fill"
                  :style="{ width: `${finalProgressPct(stagingFinalNode)}%` }"
                />
              </div>
            </div>
          </section>
        </div>

        <FinalsBracketGrid
          v-if="bracket !== null && bracket.finals.length > 0"
          :finals="bracket.finals"
          :active-final-index="activeFinalIndex"
        />

        <TimeTrialTable
          v-if="!(allFinalsCompleted && !isHeatLive) && bracket !== null && bracket.timeTrials.length > 0"
          :entries="bracket.timeTrials"
          :collapsible="true"
          :default-collapsed="true"
        />
      </template>

      <div v-else class="live-split-deck">
        <div class="live-primary-col">
          <ActiveHeatTable v-if="isHeatLive && activeHeat !== null" :heat="activeHeat" />
          <section v-else class="panel" data-testid="staging-lineup-panel">
            <div class="panel-header">
              <div>
                <h2 class="panel-title">Time Trials Staging</h2>
                <span class="muted">Waiting for next qualifying heat on the line</span>
              </div>
              <span class="badge badge-amber">Standby</span>
            </div>

            <div class="status-stat-grid">
              <div class="stat-tile">
                <span class="stat-label">Pilots Qualified</span>
                <strong class="stat-value">{{ orderedTimeTrials.length }}</strong>
              </div>
              <div class="stat-tile">
                <span class="stat-label">Current P1</span>
                <strong class="stat-value">
                  {{ ttLeader !== null ? ttLeader.pilotName : '--' }}
                </strong>
                <span v-if="ttLeader !== null" class="muted">
                  {{ formatTimeTrialMetric(ttLeader.metric) }}
                </span>
              </div>
              <div class="stat-tile">
                <span class="stat-label">Fastest Lap</span>
                <strong class="stat-value">
                  {{ fastestSingleLapMs !== null ? formatRaceTimeMs(fastestSingleLapMs) : '--' }}
                </strong>
              </div>
            </div>
          </section>
        </div>

        <div class="live-secondary-col">
          <TimeTrialTable
            v-if="bracket !== null && bracket.timeTrials.length > 0"
            :entries="bracket.timeTrials"
          />
          <section v-else class="panel">
            <div class="panel-header">
              <h2 class="panel-title">Time Trials Qualifying</h2>
              <span class="badge">0 Pilots</span>
            </div>
            <p class="muted">Qualifying standings appear here as soon as Heat #1 completes.</p>
          </section>
        </div>
      </div>
    </template>
  </div>
</template>
