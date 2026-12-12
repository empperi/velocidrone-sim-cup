<script setup lang="ts">
import { computed, onBeforeUnmount, watch } from 'vue';
import { useRoute } from 'vue-router';
import { provideDefaultRtdbUrl } from './adapters/firebaseHostingConfig';
import { provideCupData } from './composables/useCupData';

const props = defineProps<{
  readonly defaultRtdbUrl?: string | undefined;
}>();

function initialCupSearch(): string {
  if (typeof window === 'undefined') {
    return '';
  }
  if (window.location.pathname.startsWith('/overlay')) {
    return '?source=static';
  }
  return window.location.search;
}

function setOverlayModeClass(enabled: boolean): void {
  if (typeof document === 'undefined') {
    return;
  }
  document.documentElement.classList.toggle('overlay-mode', enabled);
  document.body.classList.toggle('overlay-mode', enabled);
}

const resolvedRtdbUrl = props.defaultRtdbUrl ?? import.meta.env.VITE_FIREBASE_RTDB_URL;
provideDefaultRtdbUrl(resolvedRtdbUrl);

provideCupData({
  search: initialCupSearch(),
  envRtdbUrl: resolvedRtdbUrl,
});

const route = useRoute();
const isChromeless = computed(() => route.meta.chromeless === true);

watch(
  isChromeless,
  (chromeless) => {
    setOverlayModeClass(chromeless);
  },
  { immediate: true },
);

onBeforeUnmount(() => {
  setOverlayModeClass(false);
});
</script>

<template>
  <RouterView v-if="isChromeless" />
  <div v-else class="app-shell">
    <header class="top-nav">
      <RouterLink to="/" class="brand">
        <span class="brand-dot" />
        <span>VELOCIDRONE SIM CUP</span>
      </RouterLink>
      <nav class="nav-links">
        <RouterLink to="/" class="nav-link">Cup Standings</RouterLink>
        <RouterLink to="/live" class="nav-link">Live Event</RouterLink>
      </nav>
    </header>
    <main>
      <RouterView />
    </main>
  </div>
</template>
