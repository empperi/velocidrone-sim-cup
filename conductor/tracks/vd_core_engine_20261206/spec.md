# Specification — Track 3: Pure Synchronous Race Engine (`vd-core`)

## 1. Purpose & Architectural Invariants

`crates/vd-core` is the 100% pure, deterministic race rules engine for **Velocidrone Simulator Racing Cup Tracker**. It consumes parsed `vd_types::VelocidroneEvent` telemetry and `DirectorCommand` inputs and emits updated immutable `EventState` + structured `EngineOutput` (`diffs` + `alerts`).

- **Zero I/O:** No `tokio`, `std::fs`, `std::net`, `std::env`, or OS wall-clock calls. All timestamps arrive explicitly as `UnixMicros` parameters.
- **Parallel-Safe Scope:** Edits are strictly confined to `crates/vd-core/` (including `crates/vd-core/Cargo.toml` for crate-local `proptest` dev-dependency). Do not modify root `Cargo.toml` or `vd-types`.

---

## 2. Functional Scope

### 2.1 Heat Lap & Gate Diffing (`heat_tracker.rs`)
Grounded directly in `testdata/captures/*.jsonl`:
- **Cumulative Snapshot Diffing:** Velocidrone's `racedata` repeats all active pilots on every gate pass. `HeatTracker` compares incoming `(lap, gate, time_ms, finished)` per pilot against their previous snapshot to detect genuine advancements without double-counting repeated rows.
- **Lap Timing Derivation:**
  - Tracks whether the heat uses `StartFinishGate = true` (gate 1 starts at `lap = 1`) or separate start gate (`lap = 0, gate = 1` holeshot before `lap = 1`).
  - Records individual completed lap durations by subtracting previous lap-crossing cumulative `time_ms` from current lap-crossing `time_ms`.
  - Handles the **final lap crossing** (`finished = true`, `lap = race_laps`, `gate = final_gate`, where `lap` does *not* roll over to `race_laps + 1`) by recording the final lap duration `total_time_ms - last_lap_crossing_ms`.
- **Heat Lifecycle:**
  - `RaceAction::Start` initializes a clean pending/active heat; `FinishGate` configures `start_finish_gate`; `RaceType` updates expected `race_laps`.
  - `RaceAction::Abort` sets an `abort_seen` flag so the immediately following `RaceAction::RaceFinished` transitions the heat to `Aborted` (auto-discarded, emits `DirectorAlert::HeatAborted`) rather than `ReadyToCommit` (`DirectorAlert::HeatReadyToCommit`).

### 2.2 Time Trials Ranking (`time_trials.rs`)
- **Primary Metric:** Fastest **3 consecutive laps** completed within a single accepted heat attempt (`L_i + L_{i+1} + L_{i+2}`).
- **Inclusive Fallback Hierarchy (never exclude newcomers):**
  1. `ThreeConsecutive { total_ms }` (`ASC`)
  2. `TwoConsecutive { total_ms }` (`ASC`)
  3. `SingleLap { best_lap_ms }` (`ASC`)
  4. `FurthestGate { lap DESC, gate DESC, time_ms ASC }`
- **Tie-Breaking & Roster Overrides:** Earlier `achieved_at` (`ElapsedMicros` / `UnixMicros`) wins exact ties, guaranteeing a strict total order `1..=P`. Supports RD actions to remove an accidental spectator pilot or merge/rename an alias before closing Time Trials.

### 2.3 Bump-Up Finals Seeder (`bracket.rs`)
Implements the exact mathematical partitioning from `docs/design.md` Section 3.3:
- Given `P >= 1` participants and `N ∈ 4..=6`:
  - `K = N / 2` (bump-up count) and `S = N - K` (direct Time Trial seeds per upper Final).
  - **Small field (`P <= N + 1`):** Single `A-Final` with all `P` pilots.
  - **Multi-final (`P > N + 1`):** Upper Finals receive `S` direct seeds each (`#1..=S` in A-Final, etc.), and the lowest chronological Final receives `R ∈ [K + 2, N + 1]` pilots (no lower Final ever eliminates only 1 pilot).
- Pure `seed_bump_up_bracket(entries: &[TimeTrialEntry], config: &FinalsConfig) -> Result<Vec<FinalBracketNode>, CoreError>`.

### 2.4 Finals Execution, Scoring & Export (`finals.rs` & `engine.rs`)
- **Chronological Progression:** Runs lowest Final up to `A-Final`, `heats_per_final` heats each (`1..=5`, default `5`).
- **Roster Mismatch Protection:** On `racedata` in `FinalsRunning`, checks active pilots against the current Final's roster. Missing expected pilots or unexpected active pilots raise `DirectorAlert::RosterMismatch` unless RD issues `ForceAcceptHeat`.
- **Heat Scoring:** Finished pilots ordered by `total_time_ms ASC`; if RD invokes `CutHeatShort`, unfinished active pilots are ranked behind finishers by `(lap DESC, gate DESC, time_ms ASC)`. DNS pilots receive `0` points. Configurable `points_table` (default `[10, 8, 6, 4, 2]`, `6th+ = 0`).
- **Final Standings & Bump-Up:** Sum of heat points `DESC`, ties broken strictly by `time_trial_rank ASC`. Top `K` advance (`FinalSlotOrigin::BumpUp`) into the next higher Final; eliminated pilots lock their permanent `OverallStanding`.
- **Reducer API (`engine.rs`):**
  - `EventState` (serializable with `serde` for checkpoint recovery)
  - `DirectorCommand` (`StartTimeTrials`, `CloseTimeTrials`, `ReopenTimeTrials`, `PreviewBracket { group_size }`, `ConfirmBracket`, `CommitHeat`, `ForceCommitHeat`, `DiscardHeat`, `CutHeatShort`, `RemovePilot`, `RenamePilot`, `FinalizeEvent`)
  - `StateDiff` (`MetaUpdated`, `BracketUpdated`, `ActiveHeatUpdated(Option<LiveActiveHeat>)`, `CheckpointRequired`, `EventFinalized(EventResult)`)
  - Pure `apply_protocol_event(state: EventState, now: UnixMicros, event: &VelocidroneEvent) -> (EventState, EngineOutput)` and `apply_command(state: EventState, now: UnixMicros, cmd: DirectorCommand) -> Result<(EventState, EngineOutput), CoreError>`.

---

## 3. Automated Verification Requirements

1. **Property Tests (`proptest`):** Assert bracket partitioning invariants (`R ∈ [K+2, N+1]` when `P > N+1`, exact pilot conservation, no duplicate/missing seeds, deterministic ranks) across every `P ∈ 1..=60` and `N ∈ 4..=6`.
2. **Domain & Edge-Case Tests:** Cumulative `racedata` deduplication, `lap=0` holeshot vs `StartFinishGate=true`, `finished=true` final lap duration, Time Trial 4-tier fallback ordering, cut-heat ranking, DNS scoring, roster mismatch alert + force accept, and checkpoint round-trip serialization.
3. **Ground-Truth Replay Tests:** Replay all three archived captures in `testdata/captures/*.jsonl` through `vd_protocol::parse_capture_event` + `apply_protocol_event` and assert expected laps, finishes, and aborted heat handling.
