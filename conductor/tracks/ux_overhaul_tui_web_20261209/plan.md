# Implementation Plan — Track 9: Race Director TUI & Live Web UI UX Overhaul

- **Track ID:** `ux_overhaul_tui_web_20261209`
- **Specification:** [spec.md](./spec.md)
- **Target Crates/Dirs:** `crates/vd-cli/src/tui/`, `crates/vd-cli/tests/tui_tests.rs`, `web/src/`, `web/tests/`

## Phase 1: TUI Modal Flows, Scrolling & State Reducer (`crates/vd-cli`)

- [x] **Task 1.1: Upgrade TUI state reducer & modal interactions (`crates/vd-cli/src/tui/state.rs`)**
  - [x] Write/update unit tests in `crates/vd-cli/tests/tui_tests.rs` first covering: instant `[4]/[5]/[6]` apply in `GroupSizePicker`, `[Left/Right]` + `[Enter]` preview/apply, `standings_scroll` (`[Up/Down]`) and `bracket_scroll` (`[PgUp/PgDn]` / `[` `]`), and `status_banner` auto-clearing on subsequent valid actions.
  - [x] Update `TuiUiState`, `handle_group_size_key`, `handle_main_key`, and `hotkey_hints` in `crates/vd-cli/src/tui/state.rs` to make tests pass cleanly (max 1-level nesting, zero `continue`/`break`).

## Phase 2: TUI Rendering Overhaul (`crates/vd-cli/src/tui/render.rs`)

- [x] **Task 2.1: Upgrade modal rendering with content-fitted popups, severity styling & live split preview**
  - [x] Implement content-fitted popup layout, severity border colors (Red/Cyan/Green-Yellow), action keycap bars, and live `vd_core::compute_final_sizes` bracket split preview inside `GroupSizePicker`.
- [x] **Task 2.2: Upgrade main TUI dashboard (Call-to-Grid, phase badges, keycap footer & scrolling)**
  - [x] Render human-readable phase pills, styled keycap footer highlighting `[Space]` when `ReadyToCommit`, Call-to-Grid lineup inside Active Heat when idle in `FinalsRunning`, live gap-to-leader + podium accents in Active Heat, and scrollable Standings/Bracket with overflow indicators.
- [x] **Task 2.3: Add `TestBackend` rendering tests & run Rust verification checkpoint**
  - [x] Add `TestBackend` assertions in `crates/vd-cli/tests/tui_tests.rs` for live bracket preview text, Call-to-Grid lineup rendering, scroll indicators, and modal action badges.
  - [x] Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test -p vd-cli` (and `--workspace`).

## Phase 3: Web Pure Helpers, Lap-Completion Effect & Overflow-Free Components (`web/`)

- [x] **Task 3.1: Add pure Web UX helpers and unit tests (`web/src/viewHelpers.ts`, `web/tests/`)**
  - [x] Write unit tests first for `normalizePilotColor`, `detectLapCompletions`, `formatHeatGap`, `resolveActiveFinalIndex`, and `formatTimeTrialGap`.
  - [x] Implement the pure helpers in `web/src/viewHelpers.ts`.
- [x] **Task 3.2: Overhaul `ActiveHeatTable.vue` & `TimeTrialTable.vue`**
  - [x] Fix pilot color swatches with `normalizePilotColor`, add podium rank badges, live gap-to-leader, subtle progress track, and full-lap completion light-sweep + `+LAP`/`FIN` pop effect (with `prefers-reduced-motion` support) in `ActiveHeatTable.vue`.
  - [x] Add tier badges (`3L`/`2L`/`1L`/`GATE`), gap-to-P1 column, and `collapsible` / `defaultCollapsed` toggle support to `TimeTrialTable.vue`.
- [x] **Task 3.3: Overhaul `FinalsBracketGrid.vue` for overflow-free cards, state badges & cutlines**
  - [x] Accept `activeFinalIndex`, replace cramped tables inside narrow cards with overflow-free structured pilot rows + compact heat score chips, enforce `white-space: nowrap` on badges, show distinct `LIVE NOW` / `LOCKED` / `UPCOMING` Final states, and render a dashed bump-up cutline below rank `advanceCount`.

## Phase 4: Widescreen Live Layout, Design Polish & Verification (`web/`)

- [x] **Task 4.1: Redesign `LiveRaceView.vue` with widescreen command deck & Staging lineup**
  - [x] Add Event Phase Progress Stepper (`Time Trials -> Bracket -> Finals -> Results`).
  - [x] Render hero Active Heat (paired alongside Time Trials Qualifying on widescreen during `TimeTrials`), or 2-column Staging Up-Next Lineup alongside Event/Final status when idle/staged between heats.
  - [x] Prioritize Finals Bracket above collapsible Time Trials during `BracketPreview`, `FinalsRunning`, and `EventCompleted`.
- [x] **Task 4.2: Apply broadcast-grade visual polish across `style.css`, `App.vue`, `CupStandingsView.vue`, and `RaceDetailView.vue`**
  - [x] Widen `.app-shell` (up to `1600px` desktop), refine layered surfaces/typography, add podium medallions, stat summary cards, and clickable round cards across `/` and `/races/:raceSlug`, with zero unintended horizontal scrollbars or wrapped badges.
- [x] **Task 4.3: Expand Web tests & run final Rust + Web verification checkpoint**
  - [x] Update & expand `web/tests/views.test.ts` covering lap-completion sweep triggers, color swatch normalization, staging Up-Next lineup, `LIVE NOW` / `UPCOMING` / `LOCKED` Final badges, and phase-aware section priority.
  - [x] Run `npm run lint`, `npm run typecheck`, `npm test -- --run`, and `npm run build` in `web/`.
  - [x] Verify Rust gates (`cargo fmt --all -- --check`, `cargo clippy`, `cargo test`) and clean `LF` line endings across all modified files.
