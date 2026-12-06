# Implementation Plan — Track 6: Race Director TUI & End-to-End Integration (`vd-cli`)

- **Track ID:** `vd_cli_tui_integration_20261206`
- **Specification:** [spec.md](./spec.md)
- **Target Scope:** `crates/vd-cli/` (plus minimal read-only helper on `vd-protocol` ONLY if needed to tap live parsed frames cleanly; prefer zero changes outside `crates/vd-cli/` if `vd-protocol::capture` can emit frame events or tap via `CaptureNotification` / existing `CaptureReader` + `WsFrame` notification)

> **Orchestrator & Implementing Agent Instructions:**
> - Follow `conductor/workflow.md`, `conductor/linter-configs.md`, `conductor/code_styleguides/general.md`, and `conductor/code_styleguides/rust.md` strictly:
>   - Pure functions for config resolution, TUI key state machine, and `ratatui` rendering; thin async shells for terminal/sockets/signals.
>   - Max **1 level** of `if`/`match` nesting; **zero `continue` or `break`**.
>   - **Zero inline `#[cfg(test)] mod tests` inside `src/*.rs`**—all tests live in `crates/vd-cli/tests/*.rs`.
>   - Rust 2024 module layout only (never `mod.rs` — use `src/tui.rs` + `src/tui/state.rs`, `src/tui/render.rs`, `src/tui/terminal.rs`).
>   - Concise `///` doc comments on all `pub` items (`missing_docs = "deny"`).
>   - Strictly `LF` (`\n`) line endings.

---

## Phase 1: Dependencies, TOML Config & Extended CLI Subcommands

- [ ] **Task 1.1: Wire `crates/vd-cli/Cargo.toml` dependencies & check `vd-protocol` live frame tap**
  - [ ] Add `crossterm = "0.28"`, `ratatui = "0.29"`, `serde = { workspace = true }`, `serde_json = { workspace = true }`, `toml = "0.8"`, `url = { workspace = true }`, `vd-core = { path = "../vd-core" }`, `vd-sinks = { path = "../vd-sinks" }` to `crates/vd-cli/Cargo.toml`.
  - [ ] Note: Verify whether `CaptureNotification::FrameCaptured` carries full `raw` or truncated `preview`; if full raw text/binary is needed by `vd-cli run` without losing truncation in `capture` logs, expose a clean optional raw-frame `mpsc::UnboundedSender<VelocidroneEvent>` or `RawFrame` field cleanly without breaking existing `vd-protocol` tests.
- [ ] **Task 1.2: Implement `crates/vd-cli/src/config.rs` and update `src/cli.rs`**
  - [ ] Define `CliConfig`, `EventSection`, `VelocidroneSection`, `SinksSection`, pure `parse_cli_config_toml`, and pure `merge_run_options`.
  - [ ] Extend `Commands` in `src/cli.rs` with `Run(RunArgs)`, `Replay(ReplayArgs)`, and `Resume(ResumeArgs)` while preserving `Capture` and `Inspect`.
  - [ ] Write external tests first in `crates/vd-cli/tests/cli_config_tests.rs`.
- [ ] **Phase 1 Verification Checkpoint**
  - [ ] Run `cargo fetch` (outside sandbox only if `ratatui`/`crossterm`/`toml` are uncached).
  - [ ] Run `cargo fmt --all -- --check`
  - [ ] Run `cargo clippy -p vd-cli --all-targets -- -D warnings`
  - [ ] Run `cargo test -p vd-cli --test cli_config_tests`

---

## Phase 2: Async Session Orchestrator (`run`, `replay`, `resume` & Sinks Wiring)

- [ ] **Task 2.1: Implement `crates/vd-cli/src/session.rs` & wire `src/commands.rs`**
  - [ ] Implement shared `SessionOutputs` dispatcher routing `StateDiff`s to `LocalLiveHub`, atomic `write_json_atomic` (`session_checkpoint.json`), atomic `write_event_result`, and optional `FirebaseRtdbPublisher`.
  - [ ] Implement `run_replay` feeding `CaptureReader` + `ReplayStream` -> `parse_capture_event` -> `apply_protocol_event` -> `SessionOutputs` (supporting `--instant`, `--speed <f64>`, `--headless`, and TUI command channel).
  - [ ] Implement `run_live_event` and `run_resume_event` integrating live WS capture + `vd-core` + `vd-sinks`.
  - [ ] Write end-to-end integration tests in `crates/vd-cli/tests/session_integration_tests.rs` replaying `testdata/captures/multiplayer_race_manager_2finishes_1abort.jsonl` `--instant` against `LocalLiveHub` on `127.0.0.1:0`, verifying `/api/snapshot`, `session_checkpoint.json`, and `event-result.json`.
- [ ] **Phase 2 Verification Checkpoint**
  - [ ] Run `cargo fmt --all -- --check`
  - [ ] Run `cargo clippy -p vd-cli --all-targets -- -D warnings`
  - [ ] Run `cargo test -p vd-cli --test session_integration_tests`

---

## Phase 3: `ratatui` Race Director TUI & End-to-End Release Verification

- [ ] **Task 3.1: Implement pure TUI state machine (`src/tui/state.rs`) & renderer (`src/tui/render.rs`)**
  - [ ] Implement `TuiUiState`, `ConfirmModal`, `PilotModal`, and pure `handle_key_event(ui: TuiUiState, state: &EventState, key: KeyEvent) -> (TuiUiState, TuiAction)`.
  - [ ] Implement pure `render_tui(frame: &mut Frame, model: &TuiRenderModel)` rendering status bar, context-aware left pane, bracket/alerts right pane, confirmation modal, and hotkey footer.
  - [ ] Implement RAII `TerminalGuard` (`src/tui/terminal.rs`) and async TUI loop (`src/tui.rs`) using `while` predicate without `continue`/`break`.
  - [ ] Write `tui_tests.rs` testing key state transitions and `ratatui::backend::TestBackend` rendering across `TimeTrials`, `BracketPreview`, and `FinalsRunning` + `RosterMismatch`.
- [ ] **Phase 3 Final Verification & Track Completion Checkpoint**
  - [ ] Run `cargo fmt --all -- --check`
  - [ ] Run `cargo clippy --workspace --all-targets -- -D warnings`
  - [ ] Run `cargo test --workspace`
  - [ ] Run `cargo build --release -p vd-cli`
  - [ ] Verify zero `#[cfg(test)]`, `continue`, `break`, `#[allow(`, or `mod.rs` across `crates/*/src/**/*.rs`.
  - [ ] Update `conductor/tracks/vd_cli_tui_integration_20261206/metadata.json` (`"status": "completed"`) and mark Track 6 `[x]` in `conductor/tracks.md`.
