# Implementation Plan — Track 5: Vue 3 Web App, Live Race Tracker & Static Cup Standings (`web/`)

- **Track ID:** `web_live_and_cup_20261206`
- **Specification:** [spec.md](./spec.md)
- **Target Scope:** `web/` (excluding read-only `web/src/generated/*.ts`) and sample `data/cups/2026-demo/`

> **Orchestrator & Implementing Agent Instructions:**
> - Follow `conductor/workflow.md`, `conductor/linter-configs.md`, `conductor/code_styleguides/general.md`, and `conductor/code_styleguides/typescript-vue.md` strictly:
>   - **Never** edit `web/src/generated/*.ts`; consume types directly from `src/generated/`.
>   - Enforce `max-depth: 1`, `no-continue`, `no-labels`, no `BreakStatement`, `no-param-reassign`, explicit return types, and zero `any`.
>   - Confine `Date.now` / `performance.now` strictly to `SystemClock` in `web/src/clock.ts`.
>   - Use `BypassSandbox: true` ONLY for `pnpm install` / `npm install` if needed on Windows; run `lint`, `typecheck`, `test`, and `build` inside sandbox.
>   - Strictly `LF` (`\n`) line endings.

---

## Phase 1: Vite + Vue 3 + TypeScript + ESLint Workspace & `Clock`

- [x] **Task 1.1: Initialize `web/package.json`, `tsconfig.json`, `vite.config.ts`, and `web/eslint.config.ts`**
  - [x] Configure Vue 3, Vue Router, Vite, TypeScript (`strict: true`), Vitest + `@vue/test-utils` + `jsdom`, and `eslint` / `typescript-eslint` / `eslint-plugin-vue` matching `conductor/linter-configs.md`.
- [x] **Task 1.2: Implement `web/src/clock.ts` and sample `data/cups/2026-demo/`**
  - [x] Implement `Clock`, `SystemClock`, `FakeClock`, and pure `formatRaceTimeMs` / `formatElapsedMicros`.
  - [x] Add valid sample `data/cups/2026-demo/cup-config.json` and two race JSON exports matching `EventResult` schema.

---

## Phase 2: Pure Cup Standings Aggregator, Vite Static Data Plugin & `RaceFeedAdapter`

- [x] **Task 2.1: Implement `web/src/cup-aggregator/` and `web/src/plugins/cupDataPlugin.ts`**
  - [x] Write `web/tests/cupAggregator.test.ts` first, then implement `computeCupStandings` (points, participation floor, TT bonus, drop-worst-N, deterministic tie-breakers).
  - [x] Implement Vite static build plugin loading `data/cups/*/cup-config.json` and `races/*.json` with zero runtime DB reads.
- [x] **Task 2.2: Implement `web/src/adapters/` (`RaceFeedAdapter`, `LocalWebSocketAdapter`, `FirebaseRtdbAdapter`, `FakeRaceFeedAdapter`)**
  - [x] Write `web/tests/adapters.test.ts` first, then implement message parsing and reconnect/offline handling.

---

## Phase 3: Vue 3 Views, Animated Components & Final Verification

- [x] **Task 3.1: Implement Vue 3 components, router, and views (`/`, `/races/:raceSlug`, `/live`)**
  - [x] Build `ActiveHeatTable.vue`, `FinalsBracketGrid.vue`, `TimeTrialTable.vue`, `CupStandingsView.vue`, `RaceDetailView.vue`, and `LiveRaceView.vue` using `<script setup lang="ts">` and `<TransitionGroup>`.
  - [x] Write `@vue/test-utils` tests in `web/tests/views.test.ts`.
- [x] **Phase 3 Final Verification & Track Completion Checkpoint**
  - [x] Run `npm run lint`
  - [x] Run `npm run typecheck`
  - [x] Run `npm test -- --run`
  - [x] Run `npm run build`
  - [x] Update `conductor/tracks/web_live_and_cup_20261206/metadata.json` (`"status": "completed"`) and mark Track 5 `[x]` in `conductor/tracks.md`.
