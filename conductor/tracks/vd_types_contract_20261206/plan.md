# Implementation Plan — Track 2: Canonical `vd-types` Contract & Velocidrone Wire Parser

- **Track ID:** `vd_types_contract_20261206`
- **Specification:** [spec.md](./spec.md)
- **Target Crates:** Root `Cargo.toml`, `crates/vd-types`, `crates/vd-protocol`, generated `web/src/generated/*.ts`

> **Orchestrator & Implementing Agent Instructions:**
> - Follow `conductor/workflow.md`, `conductor/linter-configs.md`, `conductor/code_styleguides/general.md`, and `conductor/code_styleguides/rust.md` strictly:
>   - Pure functions by default; max **1 level** of `if`/`match` nesting; **zero `continue` or `break`**.
>   - **Zero inline `#[cfg(test)] mod tests` inside `src/*.rs`**—all tests live in `crates/<crate>/tests/*.rs`.
>   - Rust 2024 module layout only (never `mod.rs`).
>   - Concise IDE-focused `///` doc comments on all `pub` items (`missing_docs = "deny"`).
>   - Keep all file line endings strictly `LF` (`\n`).

---

## Phase 1: `vd-types` Domain, Config, Live State & `ts-rs` Contract

- [x] **Task 1.1: Wire `ts-rs` workspace dependency and annotate `vd-types::time`**
  - [x] Add `ts-rs = { version = "10", features = ["serde-compat"] }` to root `Cargo.toml` `[workspace.dependencies]` and `crates/vd-types/Cargo.toml`.
  - [x] Derive `TS` on `UnixMicros` and `ElapsedMicros` in `crates/vd-types/src/time.rs` exporting as `"number"` to `"../../../web/src/generated/"`.
- [x] **Task 1.2: Implement `ids.rs`, `telemetry.rs`, `config.rs`, and `state.rs` in `crates/vd-types`**
  - [x] Create `crates/vd-types/src/ids.rs` (`PilotUid`, `RaceTimeMs` with pure `parse_seconds_str`, `FinalIndex`).
  - [x] Create `crates/vd-types/src/telemetry.rs` (`VelocidroneEvent`, `SessionInfo`, `RaceTypeInfo`, `RaceAction`, `PilotTelemetry`).
  - [x] Create `crates/vd-types/src/config.rs` (`FinalsConfig`, `EventConfig`, `CupConfig`).
  - [x] Create `crates/vd-types/src/state.rs` (`EventPhase`, `LiveEventMeta`, `TimeTrialMetric`, `TimeTrialEntry`, `PilotHeatResult`, `FinalSlotOrigin`, `FinalPilotStanding`, `FinalBracketNode`, `LiveBracketState`, `ActivePilotProgress`, `LiveActiveHeat`, `DirectorAlert`, `OverallStanding`, `EventResult`).
  - [x] Export modules and key types cleanly from `crates/vd-types/src/lib.rs`.
- [x] **Task 1.3: Write `vd-types` unit & TypeScript export tests**
  - [x] Create `crates/vd-types/tests/domain_types_tests.rs` testing `RaceTimeMs::parse_seconds_str`, `FinalIndex` letters/display names, `FinalsConfig::default()`, and JSON round-trips.
  - [x] Create `crates/vd-types/tests/ts_export_tests.rs` invoking `ts_rs::TS::export_all_to(...)` (or verifying generated `web/src/generated/*.ts` files exist and remain valid).
- [x] **Phase 1 Verification Checkpoint**
  - [x] Run `cargo fetch` (outside sandbox only if `ts-rs` is uncached).
  - [x] Run `cargo fmt --all -- --check`
  - [x] Run `cargo clippy --workspace --all-targets -- -D warnings`
  - [x] Run `cargo test -p vd-types`

---

## Phase 2: Defensive Velocidrone Wire Parser & Ground-Truth Fixture Tests (`crates/vd-protocol`)

- [x] **Task 2.1: Implement `crates/vd-protocol/src/parser.rs`**
  - [x] Implement pure `parse_velocidrone_json(raw: &str) -> VelocidroneEvent` handling `session` (including `+` -> space in `trackName`), `racetype`, `racestatus`, `countdown`, `FinishGate`, `spectatorChange`, `racedata` (per-pilot map with string-encoded ints/bools/times and integer `uid`), and defensive `Unknown` fallback.
  - [x] Implement pure `parse_capture_event(event: &CaptureEvent) -> Option<VelocidroneEvent>` handling both `WsBinary` UTF-8 JSON and `WsText` JSON.
  - [x] Re-export parser functions cleanly from `crates/vd-protocol/src/lib.rs`.
- [x] **Task 2.2: Write ground-truth `.jsonl` fixture tests (`crates/vd-protocol/tests/parser_fixture_tests.rs`)**
  - [x] Parse all frames across `testdata/captures/solo_race_manager_abort.jsonl`, `multiplayer_non_host_3pilots.jsonl`, and `multiplayer_race_manager_2finishes_1abort.jsonl`.
  - [x] Assert zero `Unknown` events across all three real captures and verify exact `Session`, `RaceType`, `Countdown`, `FinishGate`, `RaceStatus`, and `RaceData` values (including `lap=0` holeshot and `finished=true` on `lap=3, gate=57`).
- [x] **Phase 2 Verification Checkpoint**
  - [x] Run `cargo fmt --all -- --check`
  - [x] Run `cargo clippy --workspace --all-targets -- -D warnings`
  - [x] Run `cargo test -p vd-protocol`

---

## Phase 3: End-to-End Binding Generation & Track Completion

- [x] **Phase 3 Final Verification & Track Completion Checkpoint**
  - [x] Run `cargo fmt --all -- --check`
  - [x] Run `cargo clippy --workspace --all-targets -- -D warnings`
  - [x] Run `cargo test --workspace`
  - [x] Verify `web/src/generated/*.ts` files are generated cleanly with LF line endings.
  - [x] Verify zero `#[cfg(test)]`, `continue`, `break`, `#[allow(`, or `mod.rs` exist in `crates/*/src/**/*.rs`.
  - [x] Update `conductor/tracks/vd_types_contract_20261206/metadata.json` (`"status": "completed"`) and mark Track 2 `[x]` in `conductor/tracks.md`.
