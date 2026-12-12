# Specification: Final Race Results View & Post-Finals Completion State

## 1. Goal & Lifecycle Timing
Fix the post-Finals completion state and deliver a broadcast-grade **Final Race Standings** view across the TUI (`vd-cli`), Live Web App (`/live` & `/races/:raceSlug`), and OBS Broadcast Overlay (`/overlay`) immediately after **all Finals and their scheduled heats complete** — **before** the Race Director commits results to Firebase via `[P] Finalize`.

Currently, once the final heat of `A-Final` (`node.completed == true`) is committed:
1. `state.active_final_index` remains `Some(0)` and `EventState::to_live_active_heat()` continues returning `Heat 3/3` / `UP NEXT`, making `vd-cli` and `/live` behave as though another Finals heat remains.
2. When the Race Director eventually presses `[P] Finalize`, `state.active` becomes `false` — which drops `/live` into an offline/disconnected card and fades `/overlay` completely hidden.

This track resolves both issues cleanly:
- **Immediately upon completion of all Finals (`all_finals_completed()`):** `vd-core` stops advertising a pending heat, keeps the live stream active (`meta.active = true`, `phase = FinalsRunning`), and automatically triggers post-race Final Standings views in `/live`, `/overlay`, and `vd-cli` TUI **while awaiting `[P] Finalize`**.
- **Display Hierarchy:**
  1. **Primary (Prominent):** Final Race Classification covering **all event participants** (ordered `A-Final` through lowest Final, excluding duplicate bumped-up intermediate rows), points earned in their highest Final reached, and their **fastest single lap across all Finals race heats** (explicitly excluding Time Trials), with a purple F1-style **Fastest Lap** highlight badge even when achieved by a pilot who did not win the event.
  2. **Secondary (Alongside):** Compact **Time Trials Standings** card displaying both the **best 3 consecutive laps** (`3L`, or fallback indicator) and **best single lap** (`Best Lap`) for reference without overshadowing Final Race Standings.

---

## 2. Domain Contract & Engine (`crates/vd-types/` & `crates/vd-core/`)

### 2.1 Backwards-Compatible Type Extensions (`vd-types`)
- **`PilotHeatResult`** (`crates/vd-types/src/state.rs`):
  - Add `#[serde(default)] pub best_lap_ms: Option<RaceTimeMs>` (fastest completed full lap recorded in that specific Finals heat; `None` when DNS or zero completed laps).
- **`OverallStanding`** (`crates/vd-types/src/state.rs`):
  - Add `#[serde(default)] pub best_race_lap_ms: Option<RaceTimeMs>` (minimum `best_lap_ms` across **all** Finals heats flown by that pilot, across lower Finals and bumped-up Finals; `None` if no full lap was completed in Finals).
- Regenerate `ts-rs` bindings under `web/src/generated/` (`PilotHeatResult.ts`, `OverallStanding.ts`) and keep existing JSON archive backwards compatibility via `#[serde(default)]` in Rust and optional parsing in TypeScript (`web/src/adapters/parsers.ts`).

### 2.2 Pure Engine Logic (`vd-core`)
- **`crates/vd-core/src/finals.rs`:**
  - In `build_active_heat_result(...)`: populate `best_lap_ms: pilot.completed_laps.iter().copied().min()`.
  - In `build_dns_heat_result(...)`: initialize `best_lap_ms: None`.
  - In `collect_overall_standings(finals: &[FinalBracketNode])`: for each participant, compute `best_race_lap_ms` by scanning all `finals` nodes containing that pilot and taking the minimum `heat_result.best_lap_ms` (`min()`), capturing fast laps set in lower Finals prior to bump-up and strictly excluding Time Trials.
- **`crates/vd-core/src/engine.rs`:**
  - Add `pub fn all_finals_completed(&self) -> bool` on `EventState` (`!self.finals.is_empty() && self.finals.iter().all(|node| node.completed)`).
  - In `advance_completed_final(state, idx)`: when `idx == 0` (`A-Final` completes) or when `state.all_finals_completed()` becomes true, set `state.active_final_index = None` so `vd-core` no longer points at a "next heat".
  - In `EventState::to_live_active_heat(&self)`: return `None` when `self.phase == EventPhase::FinalsRunning && self.all_finals_completed()`, preventing any phantom active heat card while preserving `state.active = true` until explicit `DirectorCommand::FinalizeEvent`.

---

## 3. Race Director TUI (`crates/vd-cli/`)
- **`crates/vd-cli/src/tui/render.rs`:**
  - In `render_active_heat`: when `state.phase == EventPhase::FinalsRunning && state.all_finals_completed()`, render an `ALL FINALS COMPLETE — FINAL RACE STANDINGS (PRESS [P] TO FINALIZE)` table in place of `UP NEXT - CALL TO GRID`, listing overall rank (`#1..#P`), pilot name, Final reached, Final points, and best race lap across Finals heats (highlighting the overall fastest race lap row).
  - In `footer_hotkey_line`: when `state.phase == EventPhase::FinalsRunning && state.all_finals_completed()`, highlight `("P", "Finalize", true)` so the Race Director has a clear visual prompt to commit results to Firebase and export JSON.

---

## 4. Web UI & Pure Helpers (`web/`)

### 4.1 Pure Helpers (`web/src/viewHelpers.ts` & `web/src/adapters/parsers.ts`)
- **`parsers.ts`:** Parse optional `bestLapMs?: number | null` on `PilotHeatResult` (defaulting to `null` for older JSON payloads) and optional `bestRaceLapMs?: number | null` on `OverallStanding`.
- **`viewHelpers.ts`:**
  - `isAllFinalsCompleted(bracket: LiveBracketState | null): boolean` — true when `bracket !== null && bracket.finals.length > 0 && bracket.finals.every((node) => node.completed)`.
  - `FinalRaceStandingRow`: `{ overallRank, pilotName, uid, timeTrialRank, finalLabel, finalIndex, finalPoints, bestRaceLapMs, isFastestRaceLap }`.
  - `computeFinalRaceStandings(finals: readonly FinalBracketNode[], overallStandings?: readonly OverallStanding[]): { rows: readonly FinalRaceStandingRow[]; fastestRaceLapMs: number | null; fastestLapHolder: string | null }`:
    - Orders participants identically to `collect_overall_standings` (`finals` sorted `A-Final` -> lowest Final, skipping non-A-Final rows marked `advanced`).
    - Computes each pilot's fastest single race lap across **every** Final node they competed in (only `heatResults` from `finals`, never `timeTrials`).
    - Identifies `fastestRaceLapMs` and marks `isFastestRaceLap` on the pilot(s) holding that lap, independent of overall finishing position (so e.g. `#3` or a `B-Final` pilot highlights accurately).
  - `formatTimeTrialThreeLap(entry: TimeTrialEntry): string` and `formatTimeTrialSingleLap(entry: TimeTrialEntry): string`: explicit formatters showing both 3 consecutive laps (`3L` total or `--` / fallback label when `< 3` laps) and best single lap (`bestLapMs`).

### 4.2 Web Views & Components
- **`web/src/components/FinalRaceSummary.vue`:**
  - Widescreen split layout (`~64%` primary Race Final Standings panel on the left, `~36%` compact secondary Time Trials panel on the right; single-column responsive fallback on narrow viewports).
  - Left (Primary): Header callout with champion trophy pill + purple **Fastest Race Lap** pill (`driver — lap`), full classification table for all participants (`#`, `Pilot`, `Final`, `Points`, `Best Race Lap`) with purple F1-style `FL` pill and row highlight on the fastest lap holder(s).
  - Right (Secondary): Compact Time Trials card listing rank, pilot, `3-Lap`, and `Best Lap` so both qualifying metrics remain visible beside the race standings without competing visually.
- **`web/src/views/LiveRaceView.vue`:**
  - Automatically renders `<FinalRaceSummary />` whenever `isAllFinalsCompleted(bracket)` is true (and no active heat is running), replacing `Up Next · Call to Grid` / `Event Status` while keeping `<FinalsBracketGrid />` below for full heat-by-heat drilldown.
  - Shows a clear `"All Finals Complete · Pending Commit"` status badge in the live header card.
- **`web/src/views/RaceDetailView.vue`:**
  - Upgrade the archived race overview to surface `Best Race Lap` and highlight the event fastest lap holder cleanly (using `computeFinalRaceStandings` with `overallStandings` fallback for legacy archived JSON files) alongside the existing Time Trials (`3L` + `Best Lap`) table.

---

## 5. OBS Broadcast Overlay (`web/src/overlay/` & `web/src/components/overlay/`)
- **`web/src/overlay/overlayHelpers.ts` & `overlayDemoData.ts`:**
  - Extend `OverlayScene` with `'results'`, `OverlayDisplayMode` with `'event-results'`, and `OverlayDemoMode` with `'results'`.
  - Add `DEMO_COMPLETED_BRACKET_STATE` (all Finals completed, `B-Final` + `A-Final`, with a non-winner holding the overall fastest race lap) and `DEMO_RESULTS_META` for offline `?demo=results&bg=checker` positioning.
  - Update `resolveAutoMode(...)`: when `!isCountdownActive && !hasActiveHeatDisplay`, if `isAllFinalsCompleted(bracket)` is true (in `finalsRunning` or `eventCompleted`), automatically transition `/overlay` to `'event-results'`; otherwise keep showing `'bracket-full'` while Finals are still underway.
  - Support `?scene=results` explicit override when `isAllFinalsCompleted(bracket)` (or `bracket` has finals).
- **`web/src/components/overlay/OverlayResultsCard.vue` & `OverlayView.vue`:**
  - Centered translucent broadcast card (`~1240px` max width inside `.overlay-center-slot` respecting `--overlay-scale`) presenting:
    - Prominent **Final Race Standings** (all participants, Final reached pill, Points, and Fastest Race Lap column with purple `FL` highlight badge on the fastest lap holder).
    - Compact **Time Trials** side column showing Rank, Pilot, **3-Lap**, and **Best Lap**.
- Update `README.md` **OBS Broadcast Overlay** parameters (`?scene=results`, `?demo=results`).

---

## 6. Invariants & Verification
- Maintain `AGENTS.md` invariants: pure functional core / thin I/O shell, max 1 level of `if`/`match` nesting, zero `continue`/`break`, clock abstraction respected, separate `tests/` files, strictly `LF` (`\n`) line endings.
- Build `web/dist` (`npm --prefix web run build`) **before** building `vd-cli` (`cargo clean -p vd-sinks`) so `rust-embed` packs the updated overlay and live views.
- Pass all formatting, linting, typechecking, Vitest, Cargo workspace test suites, and live overlay smoke verification before closing.
