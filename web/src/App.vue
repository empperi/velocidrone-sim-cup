<script setup lang="ts">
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
