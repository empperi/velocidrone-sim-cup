# Execution Plan: Track 12 (`final_race_results_view_20261212`)

Follow TDD strictly for every code change (write failing tests first, confirm failure, implement minimal modular code passing all invariants, then verify format/lint/test gates). Phases 2 and 3 have disjoint ownership (`crates/vd-cli/` vs. `web/`) and may execute in parallel via subagents once Phase 1 locks the shared `vd-types` / `ts-rs` contract.

## Phase 1: Domain Contract (`vd-types`) & Race Engine (`vd-core`, TDD)
- [x] Write failing tests first:
  - `crates/vd-types/tests/domain_types_tests.rs`: deserialization of legacy JSON without `bestLapMs` / `bestRaceLapMs` defaults to `None`, plus roundtrip with `Some(...)`.
  - `crates/vd-core/tests/finals_tests.rs`: `score_heat_pilots` populates `PilotHeatResult.best_lap_ms` from fastest `completed_laps` (`None` for DNS/0 laps); `build_event_result` populates `OverallStanding.best_race_lap_ms` across all Finals heats flown by each pilot (including lower Finals prior to bump-up).
  - `crates/vd-core/tests/engine_replay_tests.rs`: committing the last heat of `A-Final` clears `state.active_final_index` (`None`), sets `state.all_finals_completed() == true`, and returns `None` from `to_live_active_heat()` (emitting `StateDiff::ActiveHeatUpdated(None)`) while staying in `EventPhase::FinalsRunning` with `state.active == true` until `FinalizeEvent`.
- [x] Update `crates/vd-types/src/state.rs` (`PilotHeatResult.best_lap_ms`, `OverallStanding.best_race_lap_ms` with `#[serde(default)]`) and regenerate `ts-rs` bindings (`web/src/generated/`).
- [x] Update `crates/vd-core/src/finals.rs` and `crates/vd-core/src/engine.rs` (`advance_completed_final`, `all_finals_completed`, `to_live_active_heat`).
- [x] Verify `cargo fmt --all -- --check`, `cargo clippy -p vd-types -p vd-core --all-targets -- -D warnings`, and `cargo test -p vd-types -p vd-core`.

## Phase 2: Race Director TUI Post-Finals Summary (`crates/vd-cli/`, TDD)
- [x] Write failing TUI render tests in `crates/vd-cli/tests/tui_tests.rs` verifying that when all Finals complete (before `FinalizeEvent`), `render_to_text` shows final standings with points and fastest race lap (without `UP NEXT - CALL TO GRID`) and `footer_hotkey_line` highlights `[P] Finalize`.
- [x] Update `crates/vd-cli/src/tui/render.rs` (`render_active_heat` post-finals standings summary panel with fastest-lap highlight and `footer_hotkey_line` `[P] Finalize` highlight).
- [x] Verify `cargo clippy -p vd-cli --all-targets -- -D warnings` and `cargo test -p vd-cli`.

## Phase 3: Web UI & OBS Overlay Final Standings Views (`web/`, TDD)
- [x] Write failing unit/component tests first:
  - `web/tests/adapters.test.ts`: parses `bestLapMs` and `bestRaceLapMs` cleanly when present and defaults safely when omitted.
  - `web/tests/viewHelpers.test.ts`: `isAllFinalsCompleted`, `computeFinalRaceStandings` (aggregates fastest race lap strictly from Finals heats across lower + bumped-up Finals, excludes Time Trials, highlights fastest lap on non-winner), `formatTimeTrialThreeLap`, and `formatTimeTrialSingleLap`.
  - `web/tests/views.test.ts`: `LiveRaceView` automatically displays `FinalRaceSummary` (primary race standings + fastest race lap highlight + secondary Time Trials with 3-lap and single-lap) when all Finals complete before `eventCompleted`; `RaceDetailView` renders `Best Race Lap` and highlight.
  - `web/tests/overlayHelpers.test.ts` & `web/tests/overlayViews.test.ts`: `?scene=auto` transitions to `'event-results'` when `isAllFinalsCompleted(bracket)` and idle; `?scene=results` and `?demo=results` render `OverlayResultsCard` with primary Race Final Standings (non-winner fastest lap highlighted) + secondary Time Trials (3-lap + single-lap).
- [x] Implement Web changes cleanly with max 1-level nesting and zero `Date.now()` outside `clock.ts`:
  - `web/src/adapters/parsers.ts`, `web/src/viewHelpers.ts`.
  - `web/src/components/FinalRaceSummary.vue`, `web/src/views/LiveRaceView.vue`, `web/src/views/RaceDetailView.vue`.
  - `web/src/overlay/overlayDemoData.ts`, `web/src/overlay/overlayHelpers.ts`, `web/src/components/overlay/OverlayResultsCard.vue`, `web/src/views/OverlayView.vue`.
  - `web/src/style.css` styles for primary/secondary split, purple F1-style `FL` fastest-lap badge/highlight, and OBS overlay `.overlay-results-card`.
- [x] Verify `npm --prefix web run lint`, `npm --prefix web run typecheck`, `npm --prefix web test -- --run`, and `npm --prefix web run build` (emits `web/dist/`).

## Phase 4: Embedded Release Build, Docs & Final Verification
- [x] Update `README.md` **OBS Broadcast Overlay** query parameters (`?scene=results`, `?demo=results`).
- [x] Clean embedded cache (`cargo clean -p vd-sinks` & `--release`) and run full workspace gates:
  - `cargo fmt --all -- --check`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo test --workspace`
  - `cargo build -p vd-cli` and `cargo build --release -p vd-cli`
- [x] Run end-to-end replay/smoke verification confirming pre-finalize post-Finals state serves `/overlay`, `/live`, and TUI standings properly.
- [x] Close Track 12 (`[x]`) in Conductor docs and commit after user confirmation.
