# Execution Plan: Track 15 (`mobile_responsive_web_20261219`)

Follow TDD cleanly (update/add Vitest assertions first where DOM classes/`data-label` hooks are introduced, verify, then implement minimal CSS & template changes). Leave `/overlay` 100% untouched.

## Phase 1: Component Markup Hooks & Tests (`web/`, TDD)
- [x] Add/update unit assertions in `web/tests/views.test.ts` verifying:
  - `ActiveHeatTable` rows expose semantic card-region classes and `data-label` attributes (`Lap`, `Gate`, `Time`, `Gap`) while preserving all existing testids, flash classes, and text.
  - `TimeTrialTable`, `FinalRaceSummary`, and `RaceDetailView` expose `responsive-card-table` class and `data-label` metadata for mobile card labels.
  - `CupStandingsView` wraps the multi-round table in `.sticky-table-wrap` with sticky `Pos` and `Pilot` column classes.
- [x] Run `npm --prefix web test -- --run` to confirm the new assertions fail before markup changes.
- [x] Update templates cleanly (zero script/logic churn):
  - `web/src/components/ActiveHeatTable.vue`
  - `web/src/components/TimeTrialTable.vue`
  - `web/src/components/FinalRaceSummary.vue`
  - `web/src/views/RaceDetailView.vue`
  - `web/src/views/CupStandingsView.vue`
  - `web/src/components/FinalsBracketGrid.vue` (minor mobile class polish if needed)

## Phase 2: Responsive Stylesheet (`web/src/style.css`)
- [x] Add mobile (`@media (max-width: 640px)`) chrome/spacing rules (`.app-shell`, `.top-nav`, `.panel`, `.page-title`, `.stat-strip` 2×2 grid, wrapping `.badge-fastest-lap`, `overflow-x: clip` outside `.overlay-mode`).
- [x] Add mobile stacked card CSS rules for `.heat-table` (overriding `min-width: 660px` & hiding `<colgroup>`/`<thead>`, preserving lap/finish flash animations) and `.responsive-card-table` (`TimeTrialTable`, `FinalRaceSummary`, `RaceDetailView`).
- [x] Add `.sticky-table-wrap` and sticky `Pos` + `Pilot` column styles for `CupStandingsView` (solid opaque elevated background + subtle divider shadow so scrolled round scores never bleed behind pilot names).
- [x] Add `@media (max-width: 640px)` tightening for `.bracket-pilot-row` in `FinalsBracketGrid`.
- [x] Verify zero edits were made to any `.overlay-*` styles or `Overlay*.vue` files.

## Phase 3: Quality Gates & Visual Phone Viewport Check
- [x] Run `npm --prefix web run lint`, `npm --prefix web run typecheck`, `npm --prefix web test -- --run`, and `npm --prefix web run build` (plus `VITE_DISABLE_STATIC_CUP_DATA=true` check).
- [x] Start local web preview (`vite preview`) and verify rendered pages at **`375×812`** and **`390×844`** via the browser subagent:
  - Cup Standings (`/`) — confirm zero page-level horizontal overflow and sticky Pilot column during inner round scroll.
  - Race Detail (`/cups/2026-demo/races/01-opener`) — confirm stacked classification & TT cards fit cleanly with zero horizontal overflow.
  - Live view (`/live` driven with a quick simulator or screenshot fixture) — confirm Active Heat, Time Trials, Finals Bracket, and Final Race Standings fit cleanly without horizontal scrollbars.
- [x] Close Track 15 (`[x]` in `conductor/tracks.md`, `"status": "completed"` in `metadata.json`, `Status: Completed` in `index.md`) after user confirmation.
