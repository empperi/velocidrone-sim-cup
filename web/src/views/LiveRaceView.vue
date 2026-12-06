<script setup lang="ts">
import type { RaceFeedAdapter } from '../adapters/types';
import ActiveHeatTable from '../components/ActiveHeatTable.vue';
import FinalsBracketGrid from '../components/FinalsBracketGrid.vue';
import TimeTrialTable from '../components/TimeTrialTable.vue';
import { selectLiveAdapter, useLiveRaceFeed } from '../composables/useLiveRaceFeed';
import { formatEventPhase } from '../viewHelpers';

const props = defineProps<{
  readonly adapter?: RaceFeedAdapter | undefined;
}>();

const resolvedAdapter =
  props.adapter ??
  selectLiveAdapter(
    window.location.search,
    window.location.hostname || '127.0.0.1',
    import.meta.env.VITE_FIREBASE_RTDB_URL,
  );

const { status, meta, bracket, activeHeat } = useLiveRaceFeed(resolvedAdapter);
</script>

<template>
  <div data-testid="live-race-view">
    <section v-if="status === 'offline'" class="panel offline-card" data-testid="live-offline">
      <span class="badge badge-offline">Offline</span>
      <h1 class="page-title" style="margin-top: 0.8rem">
        Event Offline — View Latest Cup Standings
      </h1>
      <p class="muted">
        No live race broadcast is currently active. Check the archived season standings below.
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
      <section class="panel" data-testid="live-header">
        <div class="panel-header">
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
          <span class="badge badge-live">Live</span>
        </div>
      </section>

      <ActiveHeatTable v-if="activeHeat !== null" :heat="activeHeat" />
      <TimeTrialTable
        v-if="bracket !== null && bracket.timeTrials.length > 0"
        :entries="bracket.timeTrials"
      />
      <FinalsBracketGrid
        v-if="bracket !== null && bracket.finals.length > 0"
        :finals="bracket.finals"
      />
    </template>
  </div>
</template>
