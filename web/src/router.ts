import { createRouter, createWebHistory, type Router } from 'vue-router';
import CupStandingsView from './views/CupStandingsView.vue';
import LiveRaceView from './views/LiveRaceView.vue';
import OverlayView from './views/OverlayView.vue';
import RaceDetailView from './views/RaceDetailView.vue';

/**
 * Creates the application {@link Router} instance for Cup Standings, Race Archive, Live Race, and OBS Overlay views.
 */
export function createAppRouter(): Router {
  return createRouter({
    history: createWebHistory(),
    routes: [
      {
        path: '/',
        name: 'cup-standings',
        component: CupStandingsView,
      },
      {
        path: '/cups/:cupId/races/:raceSlug',
        name: 'cup-race-detail',
        component: RaceDetailView,
        props: true,
      },
      {
        path: '/races/:raceSlug',
        name: 'race-detail',
        component: RaceDetailView,
        props: true,
      },
      {
        path: '/live',
        name: 'live-race',
        component: LiveRaceView,
      },
      {
        path: '/overlay',
        name: 'obs-overlay',
        component: OverlayView,
        meta: { chromeless: true },
      },
    ],
  });
}
