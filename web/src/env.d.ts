/// <reference types="vite/client" />

declare module 'virtual:cup-data' {
  import type { CupStandingsSummary } from './cup-aggregator/aggregate';

  /**
   * Static season Cup dataset precomputed at Vite build time.
   */
  export interface CupDataset {
    readonly cupId: string;
    readonly summary: CupStandingsSummary;
  }

  /**
   * All season Cup datasets bundled from `data/cups/`.
   */
  export const cupDatasets: readonly CupDataset[];
}

declare module '*.vue' {
  import type { DefineComponent } from 'vue';

  const component: DefineComponent<Record<string, never>, Record<string, never>, unknown>;
  export default component;
}
