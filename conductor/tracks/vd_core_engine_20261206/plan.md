# Implementation Plan — Track 3: Pure Synchronous Race Engine (`vd-core`)

- **Track ID:** `vd_core_engine_20261206`
- **Specification:** [spec.md](./spec.md)
- **Target Crate:** `crates/vd-core/` ONLY (do not modify root `Cargo.toml` or `vd-types`)

> **Orchestrator & Implementing Agent Instructions:**
> - Follow `conductor/workflow.md`, `conductor/linter-configs.md`, `conductor/code_styleguides/general.md`, and `conductor/code_styleguides/rust.md` strictly:
>   - 100% pure synchronous Rust (`vd-core` has zero `tokio`, `std::fs`, `std::net`, or wall-clock calls).
>   - Max **1 level** of `if`/`match` nesting; **zero `continue` or `break`**.
>   - **Zero inline `#[cfg(test)] mod tests` inside `src/*.rs`**—all tests live in `crates/vd-core/tests/*.rs`.
>   - Rust 2024 module layout only (never `mod.rs`).
>   - Concise `///` doc comments on all `pub` items (`missing_docs = "deny"`).
>   - Strictly `LF` (`\n`) line endings.

---

## Phase 1: Core Errors, Heat Tracker & Time Trial Ranking

- [x] **Task 1.1: Configure `crates/vd-core/Cargo.toml` and `src/error.rs`**
  - [x] Add `vd-types = { workspace = true }`, `serde = { workspace = true }`, `thiserror = { workspace = true }` to `[dependencies]`, and `proptest = "1"`, `serde_json = { workspace = true }`, `vd-protocol = { workspace = true }` to `[dev-dependencies]` (keep `proptest` local to `vd-core/Cargo.toml` to avoid touching root `Cargo.toml`).
  - [x] Create `crates/vd-core/src/error.rs` defining `CoreError` via `thiserror::Error` (invalid phase transition, invalid group size `N`, empty roster, heat not ready, roster mismatch, unknown pilot).
- [x] **Task 1.2: Implement `crates/vd-core/src/heat_tracker.rs`**
  - [x] Implement pure `HeatSnapshot` / `HeatTracker` tracking `race_laps`, `start_finish_gate`, `countdown`, `abort_seen`, per-pilot previous `(lap, gate, time_ms, finished)`, cumulative lap-crossing times, completed lap durations (`Vec<RaceTimeMs>`), and `ActivePilotProgress`.
  - [x] Handle `lap=0` holeshot vs `StartFinishGate=true`, `finished=true` final lap delta without lap rollover, and `Abort` + `RaceFinished` vs normal `RaceFinished`.
  - [x] Write unit tests first in `crates/vd-core/tests/heat_tracker_tests.rs`.
- [x] **Task 1.3: Implement `crates/vd-core/src/time_trials.rs`**
  - [x] Implement pure `compute_best_time_trial_metric(laps: &[RaceTimeMs], max_lap: u32, max_gate: u32, max_time_ms: RaceTimeMs)` and `rank_time_trials(...) -> Vec<TimeTrialEntry>` enforcing the 4-tier metric hierarchy and deterministic earlier-timestamp tie-breaking.
  - [x] Write unit tests first in `crates/vd-core/tests/time_trials_tests.rs`.
- [x] **Phase 1 Verification Checkpoint**
  - [x] Run `cargo fmt --all -- --check`
  - [x] Run `cargo clippy -p vd-core --all-targets -- -D warnings`
  - [x] Run `cargo test -p vd-core`

---

## Phase 2: Bump-Up Finals Seeder, Finals Scoring & Property Tests

- [x] **Task 2.1: Implement `crates/vd-core/src/bracket.rs`**
  - [x] Implement pure `compute_final_sizes(participant_count: usize, target_group_size: u8) -> Result<Vec<usize>, CoreError>` and `seed_bump_up_bracket(entries: &[TimeTrialEntry], config: &FinalsConfig) -> Result<Vec<FinalBracketNode>, CoreError>`.
  - [x] Write deterministic unit tests and `proptest` property tests in `crates/vd-core/tests/bracket_tests.rs` verifying `R ∈ [K+2, N+1]` and exact pilot conservation for all `P ∈ 1..=60` and `N ∈ 4..=6`.
- [x] **Task 2.2: Implement `crates/vd-core/src/finals.rs`**
  - [x] Implement pure `score_heat_pilots` (handling finished pilots, `CutHeatShort` unfinished ranking, DNS `0` points, and roster mismatch detection), `recompute_final_standings` (points `DESC`, `time_trial_rank ASC`), `advance_bump_ups_and_eliminations`, and `build_event_result`.
  - [x] Write unit tests first in `crates/vd-core/tests/finals_tests.rs`.
- [x] **Phase 2 Verification Checkpoint**
  - [x] Run `cargo fmt --all -- --check`
  - [x] Run `cargo clippy -p vd-core --all-targets -- -D warnings`
  - [x] Run `cargo test -p vd-core`

---

## Phase 3: Top-Level Reducer (`engine.rs`) & Ground-Truth Fixture Replay Tests

- [x] **Task 3.1: Implement `crates/vd-core/src/engine.rs` and `src/lib.rs`**
  - [x] Define `EventState` (`Serialize`, `Deserialize`), `DirectorCommand`, `StateDiff`, and `EngineOutput`.
  - [x] Implement pure `EventState::new(config: EventConfig, now: UnixMicros)`, `apply_protocol_event(...) -> (EventState, EngineOutput)`, and `apply_command(...) -> Result<(EventState, EngineOutput), CoreError>`.
  - [x] Expose clean re-exports in `crates/vd-core/src/lib.rs`.
- [x] **Task 3.2: Write full lifecycle & `.jsonl` fixture replay tests (`crates/vd-core/tests/engine_replay_tests.rs`)**
  - [x] Test end-to-end event lifecycle (`LobbySetup` -> `TimeTrials` -> `BracketPreview` -> `FinalsRunning` -> `EventCompleted` -> `EventResult`) + checkpoint JSON round-trip.
  - [x] Replay all three `testdata/captures/*.jsonl` fixtures through `vd_protocol::parse_capture_event` + `apply_protocol_event`, asserting expected lap durations (`166_040ms` & `128_717ms` finishes, `HeatAborted` on Heat 3, and 3-pilot tracking).
- [x] **Phase 3 Final Verification & Track Completion Checkpoint**
  - [x] Run `cargo fmt --all -- --check`
  - [x] Run `cargo clippy --workspace --all-targets -- -D warnings`
  - [x] Run `cargo test --workspace`
  - [x] Verify zero `#[cfg(test)]`, `continue`, `break`, `#[allow(`, or `mod.rs` in `crates/vd-core/src/**/*.rs`.
  - [x] Update `conductor/tracks/vd_core_engine_20261206/metadata.json` (`"status": "completed"`) and mark Track 3 `[x]` in `conductor/tracks.md`.
