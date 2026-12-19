<script setup lang="ts">
import { computed } from 'vue';
import { useDefaultRtdbUrl } from '../adapters/firebaseHostingConfig';
import type { RaceFeedAdapter } from '../adapters/types';
import type { Clock } from '../clock';
import OverlayBracketCard from '../components/overlay/OverlayBracketCard.vue';
import OverlayCountdownCard from '../components/overlay/OverlayCountdownCard.vue';
import OverlayPositionTower from '../components/overlay/OverlayPositionTower.vue';
import OverlayResultsCard from '../components/overlay/OverlayResultsCard.vue';
import OverlayStagingCard from '../components/overlay/OverlayStagingCard.vue';
import { useLiveRaceFeed } from '../composables/useLiveRaceFeed';
import type { EventPhase } from '../generated/EventPhase';
import {
  parseOverlayOptions,
  resolveOverlayFinalNode,
  resolveOverlayMode,
  selectOverlayAdapter,
  type OverlayLocationLike,
} from '../overlay/overlayHelpers';
import { resolveActiveFinalIndex } from '../viewHelpers';

const props = defineProps<{
  readonly adapter?: RaceFeedAdapter | undefined;
  readonly search?: string | undefined;
  readonly clock?: Clock | undefined;
  readonly staleAfterMs?: number | undefined;
}>();

function currentLocation(): OverlayLocationLike {
  if (typeof window === 'undefined') {
    return { host: '127.0.0.1:9000', hostname: '127.0.0.1', protocol: 'http:' };
  }
  return window.location;
}

const resolvedSearch = props.search ?? (typeof window !== 'undefined' ? window.location.search : '');
const options = computed(() => parseOverlayOptions(resolvedSearch));

const resolvedAdapter =
  props.adapter ?? selectOverlayAdapter(resolvedSearch, currentLocation(), useDefaultRtdbUrl());

const effectiveStaleAfterMs =
  options.value.demo !== false ? Number.POSITIVE_INFINITY : props.staleAfterMs;

const { status, meta, bracket, activeHeat } = useLiveRaceFeed(resolvedAdapter, {
  clock: props.clock,
  staleAfterMs: effectiveStaleAfterMs,
});

const phase = computed<EventPhase | null>(() => meta.value?.phase ?? activeHeat.value?.phase ?? null);
const finals = computed(() => bracket.value?.finals ?? []);
const timeTrials = computed(() => bracket.value?.timeTrials ?? []);

const displayMode = computed(() =>
  resolveOverlayMode(options.value, status.value, meta.value, bracket.value, activeHeat.value),
);

const activeFinalIndex = computed<number | null>(() =>
  resolveActiveFinalIndex(activeHeat.value, finals.value, phase.value),
);

const activeFinalNode = computed(() =>
  resolveOverlayFinalNode(activeHeat.value, finals.value, phase.value),
);
</script>

<template>
  <div
    class="overlay-stage"
    :class="[
      options.anchor === 'right' ? 'is-anchor-right' : 'is-anchor-left',
      { 'is-checker-bg': options.checkerBg },
    ]"
    :style="{ '--overlay-scale': String(options.scale) }"
    :data-display-mode="displayMode"
    data-testid="overlay-stage"
  >
    <Transition name="overlay-fade" mode="out-in">
      <OverlayCountdownCard
        v-if="displayMode === 'countdown' && activeHeat !== null"
        key="countdown"
        :heat="activeHeat"
        :meta="meta"
        :active-final="activeFinalNode"
      />

      <OverlayPositionTower
        v-else-if="displayMode === 'heat-tower' && activeHeat !== null"
        key="heat-tower"
        :heat="activeHeat"
        :meta="meta"
        :active-final="activeFinalNode"
      />

      <OverlayStagingCard
        v-else-if="displayMode === 'final-card'"
        key="final-card"
        variant="final"
        :meta="meta"
        :final-node="activeFinalNode"
        :time-trials="timeTrials"
      />

      <OverlayStagingCard
        v-else-if="displayMode === 'tt-card'"
        key="tt-card"
        variant="tt"
        :meta="meta"
        :final-node="null"
        :time-trials="timeTrials"
      />

      <OverlayBracketCard
        v-else-if="displayMode === 'bracket-full'"
        key="bracket-full"
        :meta="meta"
        :finals="finals"
        :active-final-index="activeFinalIndex"
      />

      <OverlayResultsCard
        v-else-if="displayMode === 'event-results'"
        key="event-results"
        :meta="meta"
        :finals="finals"
        :time-trials="timeTrials"
      />
    </Transition>
  </div>
</template>
