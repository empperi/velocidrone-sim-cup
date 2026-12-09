<script setup lang="ts">
import { provideDefaultRtdbUrl } from './adapters/firebaseHostingConfig';
import { provideCupData } from './composables/useCupData';

const props = defineProps<{
  readonly defaultRtdbUrl?: string | undefined;
}>();

const resolvedRtdbUrl = props.defaultRtdbUrl ?? import.meta.env.VITE_FIREBASE_RTDB_URL;
provideDefaultRtdbUrl(resolvedRtdbUrl);

provideCupData({
  search: typeof window !== 'undefined' ? window.location.search : '',
  envRtdbUrl: resolvedRtdbUrl,
});
</script>

<template>
  <div class="app-shell">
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
