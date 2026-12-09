# Specification — Track 9: Race Director TUI & Live Web UI UX Overhaul

## 1. Goal & Scope
Deliver a cohesive, broadcast-grade UX overhaul across both the **Race Director TUI (`crates/vd-cli`)** and the **Vue 3 Web Application (`web/`)**:
- Make TUI modal workflows effortless and unmistakable (instant numeric selection in `GroupSizePicker` with live bracket split preview, clear severity styling, and explicit action buttons).
- Surface critical race-night data first: Call-to-Grid lineups between heats, clear commit/alert callouts, and scrollable standings/brackets.
- Overhaul the Web UI with a widescreen, phase-aware command-deck layout that uses horizontal space effectively, eliminates Finals card horizontal scrollbars and wrapped badges, fixes pilot color swatches, adds a sleek full-lap completion visual effect, and elevates visual polish across all pages.

### Boundaries & Invariants
- **Target Directories:** `crates/vd-cli/src/tui/`, `crates/vd-cli/tests/tui_tests.rs`, `web/src/`, `web/tests/`.
- **Zero Breaking Core Changes:** Reuse `vd_core::compute_final_sizes` directly without modifying `vd-types`, `vd-protocol`, `vd-core`, or `vd-sinks`.
- **Architecture & Style:** Strictly follow `conductor/code_styleguides/general.md`, `rust.md`, and `typescript-vue.md` (Functional Core / Imperative Shell, max 1-level `if`/`match` nesting, zero `continue`/`break`, `Clock` abstraction, separate test files, strictly `LF` line endings).

---

## 2. Part 1 — Race Director TUI UX Overhaul (`crates/vd-cli`)

### 2.1 Intuitive Modal Flows & Instant Actions
1. **Instant-Apply `GroupSizePicker` with Live Bracket Split Preview:**
   - Pressing `[4]`, `[5]`, or `[6]` **immediately dispatches** `DirectorCommand::PreviewBracket { group_size }` and closes the modal (setting a clear confirmation `status_banner`, e.g. `"Finals group size set to 5"`).
   - `[Left/Right]` (or `[H/L]`) moves focus across three visual option cards `[ 4 ]`, `[ 5 ]`, `[ 6 ]`, and `[Enter]` applies the highlighted option.
   - Inside the modal, compute and render a **live bracket split preview** using `vd_core::compute_final_sizes(state.time_trials.len(), highlighted)` (e.g., `"10 pilots -> A-Final (2), B-Final (2), C-Final (2), D-Final (4) · top 2 bump up"`).
2. **Consistent Modal Sizing, Severity Borders & Action Badges:**
   - Size modals cleanly to their content (using fixed/min-capped dimensions rather than sparse `60% x 45%` boxes).
   - Color-code modal borders by severity: Red for destructive actions (`DiscardHeat`, `Quit`), Cyan for configuration/pickers (`GroupSizePicker`, `PilotManager`), Green/Yellow for phase transitions (`CloseTimeTrials`, `ReopenTimeTrials`, `FinalizeEvent`).
   - Render unmistakable inverted/bold action button badges at the bottom of every modal (`[Y / Enter] Confirm` vs `[N / Esc] Cancel`; `[4]/[5]/[6] Apply Now`, `[Enter] Apply`, `[Esc] Cancel`; `[Del / Enter] Remove`, `[Esc] Close`).
3. **Auto-Clearing Transient Banners:**
   - Clear stale `status_banner` on subsequent valid user actions (when no new banner is set) so outdated hints or warnings do not linger indefinitely in the footer.

### 2.2 Call-to-Grid Staging & Active Heat Prominence
1. **Call-to-Grid Lineup When Idle in Finals:**
   - When `phase == EventPhase::FinalsRunning` and `heat_tracker.pilots.is_empty()` (idle between heats), render the active Final's expected pilot lineup inside the Active Heat panel (`UP NEXT — CALL TO GRID`) showing each pilot's rank, name, TT seed, current Final points, and `PROMOTED` marker.
2. **State-Driven Active Heat Borders & Enriched Telemetry Rows:**
   - Color the Active Heat panel border and status pill by lifecycle/alert state: Amber during `Countdown`, bright Green (`READY TO COMMIT — PRESS [Space]`) when `ReadyToCommit`, Red when a `RosterMismatch` alert is active.
   - Add podium accents (`P1` Gold, `P2` Silver/Cyan, `P3` Bronze/Yellow), live gap-to-leader (`LEADER` / `+1.240s` / `+1 Lap`), and colored `FIN` / `RUN` badges.

### 2.3 Human-Readable Status Bar, Keycap Footer & Panel Scrolling
1. **Clean Phase Badges:** Replace raw Debug phase strings (`FinalsRunning`) with styled human-readable labels (`LOBBY SETUP`, `TIME TRIALS`, `BRACKET PREVIEW`, `FINALS`, `COMPLETED`) alongside pilot/heat counts.
2. **Keycap Footer:** Style hotkeys as compact keycap chips (`[Space]` Commit Heat, `[E]`/`[P]` Advance, etc.) and highlight `[Space] Commit Heat` in bright green when `heat_tracker.lifecycle == HeatLifecycle::ReadyToCommit`.
3. **Scrollable Standings & Bracket Panels:**
   - Track `standings_scroll: usize` and `bracket_scroll: usize` in `TuiUiState` (adjusted via `[Up/Down]` for Standings and `[PgUp/PgDn]` or `[` / `]` for Bracket when no modal is open), clamped cleanly to content bounds with visible overflow indicators (`rows 1-8 of 14`) so 10+ pilots or multi-Final brackets never clip silently.

---

## 3. Part 2 — Live Web UI & Broadcast Design Overhaul (`web/`)

### 3.1 Widescreen Horizontal Command-Deck Layout & Information-First Hierarchy
1. **Widescreen Container & Phase Progress Stepper:**
   - Expand `.app-shell` max width (up to `1600px` on desktop) to utilize horizontal screen real estate cleanly while remaining responsive on tablet/mobile.
   - Add a sleek **Event Phase Progress Bar** (`Time Trials -> Bracket -> Finals -> Results`) in the `/live` header with pulsing `LIVE` status and compact track/heat metadata pills.
2. **Information-First `/live` Composition:**
   - **Active Heat Flying (`raceActive === true || countdown !== null`):**
     - `ActiveHeatTable` commands top-priority hero focus.
     - During `TimeTrials`, display a **2-column widescreen deck** (`Live Heat` alongside `Time Trials Qualifying`) so spectators see live laps and live qualifying standings side by side.
     - During `FinalsRunning`, show `ActiveHeatTable` (top hero) with the active Final's live cumulative standings / Finals bracket right below.
   - **Outside Active Heat (Staged / Idle / `BracketPreview`):**
     - Show a **2-column widescreen Staging Deck**:
       - **Left — Up Next / Lineup Card:** Displays the exact next/active Final lineup (pilot cards with TT rank, current points, `PROMOTED`/`DIRECT` tag, `Heat X/Y`, plus staging status if the previous heat just finished) or Time Trials staging summary (current leader, fastest lap, pilot count).
       - **Right — Current Event Status / Active Final Standings:** Displays live qualifying summary or active Final leaderboard right beside the lineup.
   - **Phase-Aware Section Priority:**
     - During `BracketPreview`, `FinalsRunning`, and `EventCompleted`, render **Finals Bracket** *above* Time Trials.
     - Make `TimeTrialTable` collapsible (expanded by default in `TimeTrials`, collapsed into a compact header bar with 1-click toggle and pilot count badge once Finals begin).

### 3.2 Overflow-Free Finals Bracket Cards & Visual Clarity (`FinalsBracketGrid.vue`)
1. **Eliminate Horizontal Scrollbars & Wrapped Badges:**
   - Enforce `white-space: nowrap; flex-shrink: 0;` across all `.badge` and tag pills so labels like `LIVE NOW`, `LOCKED`, `↑ BUMP`, `PROMOTED`, and `A–Z` never wrap mid-word.
   - Redesign Finals bracket cards (`minmax(420px, 1fr)` grid on widescreen, single column on mobile) using structured, overflow-free pilot rows instead of cramped 5-column tables: rank badge, pilot name + non-wrapping status pill, TT seed, compact per-heat score chips (`10`, `8`, `6`, `DNS`), and bold total points — with **zero horizontal scrollbar** at normal desktop widths.
2. **Distinct Final State Badges & Card Highlights:**
   - Pass `activeFinalIndex` from `LiveRaceView.vue` (via pure `resolveActiveFinalIndex(activeHeat, finals)` in `viewHelpers.ts`) so cards clearly differentiate:
     - **Active Final:** Glowing cyan accent border + pulsing `LIVE NOW` badge.
     - **Completed Final:** Green `LOCKED` badge + subtle highlight on advancing pilots.
     - **Upcoming Final:** Muted `UPCOMING` badge (fixing the bug where all unfinished Finals showed `In Progress`).
3. **Bump-Up Advancement Cutline:**
   - In every feeder Final (`advanceCount > 0`), render a crisp dashed advancement cutline rule separating rank `advanceCount` from rank `advanceCount + 1` (`Top K bump up`) so spectators immediately see the promotion bubble.

### 3.3 Full-Lap Completion Visual Effect & Fixed Pilot Color Swatches (`ActiveHeatTable.vue`)
1. **Fix Pilot Color Swatches:**
   - Add pure `normalizePilotColor(raw)` in `viewHelpers.ts` converting bare 6-digit hex strings from Velocidrone (`"FFA300"`) into valid CSS `#FFA300` (with `#` passthrough and safe fallback accent). Apply in `ActiveHeatTable.vue` so every pilot swatch and accent bar renders accurately.
2. **Full-Lap Completion Visual Effect:**
   - Add pure `detectLapCompletions(previousPilots, currentPilots)` in `viewHelpers.ts` identifying pilots whose `lap` incremented (`next.lap > prev.lap`) or who transitioned to `finished === true`.
   - When a pilot completes a full lap (or finishes), trigger a crisp, GPU-accelerated telemetry light-sweep shimmer across that pilot's row tinted by their normalized pilot color, paired with a brief animated `+LAP` (or `FIN`) pill pop (automatically disabled under `@media (prefers-reduced-motion: reduce)`).
3. **Live Heat Telemetry Polish:**
   - P1/P2/P3 podium rank treatments, live gap-to-leader (`LEADER` / `+0.412s` / `+1 Lap`) computed purely via `formatHeatGap(leader, pilot)`, and a subtle per-pilot progress bar along the row.

### 3.4 Cohesive Design Polish Across All Views (`App.vue`, `TimeTrialTable.vue`, `CupStandingsView.vue`, `RaceDetailView.vue`, `style.css`)
- Unified broadcast dark telemetry palette, subtle radial depth, clean typographic hierarchy, tabular figures, podium medallions (`#1` gold, `#2` silver, `#3` bronze), tier badges (`3L` / `2L` / `1L` / `GATE`) and gap-to-P1 in `TimeTrialTable.vue`, polished stat cards and clickable round cards in `CupStandingsView.vue` and `RaceDetailView.vue`.

---

## 4. Verification & Acceptance Criteria
- **Rust (`crates/vd-cli`):**
  - `cargo fmt --all -- --check`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo test --workspace` (or targeted `vd-cli` test verification if sandbox MSVC `INCLUDE` affects `ring` rebuilds — note any environment caveat explicitly)
  - New/updated tests in `crates/vd-cli/tests/tui_tests.rs` verifying instant `GroupSizePicker` `[4]/[5]/[6]` dispatch, live `compute_final_sizes` bracket preview rendering, Call-to-Grid active heat rendering, and standings/bracket scroll handling.
- **Web (`web/`):**
  - `npm run lint`
  - `npm run typecheck`
  - `npm test -- --run`
  - `npm run build`
  - New/updated Vitest tests verifying `normalizePilotColor`, `detectLapCompletions`, `formatHeatGap`, `resolveActiveFinalIndex`, lap-completion visual class trigger, phase-aware ordering, `LIVE NOW` / `UPCOMING` / `LOCKED` Final card badges, and Staging Up-Next lineup display.
