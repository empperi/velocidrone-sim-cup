# Specification — Track 6: Race Director TUI & End-to-End Integration (`vd-cli`)

## 1. Purpose

Tracks 1–5 built and unit-tested every layer independently (`vd-types`, `vd-protocol`, `vd-core`, `vd-sinks`, and `web/`). Track 6 wires everything into a single runnable `vd-cli` application with:
1. **`vd-cli run`** — Live Velocidrone event orchestration (auto-reconnecting WS capture + lossless `.jsonl` backup + `vd-core` race engine + atomic `session_checkpoint.json` + local `axum` WS server `:9000` + optional Firebase RTDB sink + interactive `ratatui` TUI or `--headless` mode).
2. **`vd-cli replay <path.jsonl>`** — Deterministic offline replay (`--speed 1.0`, `--speed 10.0`, `--instant`) driving the **exact same** `vd-core` engine, `vd-sinks` local WS server (`:9000`), and `ratatui` TUI so you can run the full stack live against real captured telemetry and inspect it in `web/` (`/live?source=local`) without launching Velocidrone.
3. **`vd-cli resume <checkpoint.json>`** — Restores an interrupted `EventState` from `session_checkpoint.json` and reconnects cleanly to Velocidrone (or runs offline review/export).

---

## 2. Functional Scope

### 2.1 Configuration & CLI Extensions (`crates/vd-cli/src/config.rs`, `src/cli.rs`)
- **TOML Config (`vd-cli.toml` optional via `--config <PATH>`):**
  - `[event]`: `event_id`, `title`, `track_name`, `target_group_size` (`4`), `heats_per_final` (`5`), `points_table` (`[10, 8, 6, 4, 2]`), `tie_break_by_time_trial_rank` (`true`)
  - `[velocidrone]`: `url` (optional), `port` (`60003`), `retry_ms` (`2000`)
  - `[sinks]`: `local_ws_addr` (`127.0.0.1:9000`), `checkpoint_path` (`session_checkpoint.json`), `export_path` (optional), `firebase_url` (optional), `firebase_auth_env` (`VD_FIREBASE_AUTH` env var name—never store raw secrets in tracked configs)
- **Preserved Existing Subcommands:** Keep `vd-cli capture` and `vd-cli inspect` working identically.
- **New Subcommands:**
  - `vd-cli run`: `--config <PATH>`, `--event-id`, `--title`, `--url` / `--port`, `--capture-out`, `--checkpoint`, `--export`, `--local-ws <ADDR>`, `--firebase-url`, `--headless`
  - `vd-cli replay <path.jsonl>`: `--speed <F64>` (`1.0`), `--instant` (conflicts with `--speed`), `--config`, `--local-ws <ADDR>`, `--export`, `--headless`
  - `vd-cli resume <checkpoint.json>`: `--config`, `--url` / `--port`, `--local-ws <ADDR>`, `--firebase-url`, `--headless`

### 2.2 Async Session Runtime (`crates/vd-cli/src/session.rs`)
- **Shared Runtime Loop:** Both `run`, `replay`, and `resume` drive the same `apply_protocol_event` / `apply_command` reducer and dispatch `EngineOutput.diffs` & `alerts`:
  - `MetaUpdated` -> `LocalLiveHub::update_meta` + optional Firebase `PendingPatches`
  - `BracketUpdated` -> `LocalLiveHub::update_bracket` + optional Firebase `PendingPatches`
  - `ActiveHeatUpdated` -> `LocalLiveHub::update_active_heat` + optional Firebase `PendingPatches` (coalesced max `4 Hz`)
  - `CheckpointRequired` -> atomic `write_json_atomic` to `session_checkpoint.json`
  - `EventFinalized(result)` -> atomic `write_event_result` to `--export` path (default `event-result-<event_id>.json`)
- **Live Capture + Engine Multiplexing:** In `run` / `resume`, raw WebSocket frames are persisted to `.jsonl` *first* inside `vd-protocol` (or alongside `CaptureNotification` / frame tap channel) before feeding `parse_capture_event` -> `apply_protocol_event`, ensuring zero telemetry loss even on unexpected frames.

### 2.3 Race Director TUI (`crates/vd-cli/src/tui.rs` + submodules)
Follows `docs/design.md` Section 4.2:
- **Pure TUI ViewModel & Key Reducer (`tui/state.rs`):**
  - Maps `crossterm` key events into `TuiAction` (`None`, `Dispatch(DirectorCommand)`, `OpenConfirm(PendingAction)`, `ConfirmModal`, `CancelModal`, `OpenPilotModal`, `Quit`) without touching terminal I/O.
  - Confirmation modal required for destructive actions (`DiscardHeat`, `CloseTimeTrials`, `ReopenTimeTrials`, `CutHeatShort`, `FinalizeEvent`, `Quit`).
  - Context-sensitive pilot management modal (`[R]`): remove accidental spectator in `TimeTrials` or cycle `group_size` (`4..=6`) in `BracketPreview`.
- **Pure Ratatui Renderer (`tui/render.rs`):**
  - Top status bar: Velocidrone connection badge, `.jsonl` / replay indicator, Local WS bind address (`http://127.0.0.1:9000`), Cloud sink indicator (`RTDB` / `LOCAL ONLY`), current `EventPhase`.
  - Left pane: context-aware active heat live leaderboard + Time Trial rankings (in `TimeTrials`) or Final heat points matrix + bump-up cutoff line (in `FinalsRunning`).
  - Right pane: A–Z Finals bracket ladder + recent `DirectorAlert` / event log (high-visibility highlight on `RosterMismatch`, `HeatReadyToCommit`, `HighFrameRateSuspectedImu`).
  - Footer hotkey bar: `[Space]` Commit Heat, `[D]` Discard Heat, `[C]` Cut Heat, `[P]` Advance Phase, `[R]` Roster/Group Size, `[Q]` Quit.
- **RAII `TerminalGuard` (`tui/terminal.rs`):** Ensures raw mode & alternate screen are always restored on exit or error.

---

## 3. Automated & Live End-to-End Verification Requirements

1. **`cli_config_tests.rs`:** TOML parsing, CLI overrides, `--speed` / `--instant` conflict validation, and `replay` / `run` / `resume` argument parsing.
2. **`tui_tests.rs`:**
   - Pure key-to-command state machine tests (confirmation modal flow for `[D]`/`[P]`/`[C]`/`[Q]`, `[Space]` commit, `[R]` pilot removal / group size toggle).
   - `ratatui::backend::TestBackend` rendering snapshot tests across `TimeTrials`, `BracketPreview`, and `FinalsRunning` (including `RosterMismatch` alert banner).
3. **`session_integration_tests.rs`:**
   - End-to-end headless `vd-cli replay testdata/captures/multiplayer_race_manager_2finishes_1abort.jsonl --instant` feeding `vd-core` + `LocalLiveHub` on `127.0.0.1:0` + `session_checkpoint.json` + `event-result.json`, verifying HTTP `GET /api/snapshot` returns populated `LiveEventMeta` and `LiveBracketState` and `EventResult` matches expected Time Trial standings.
4. **Live Manual Run Verification Playbook (for Human Maintainer):**
   - Terminal 1: `.\target\release\vd-cli.exe replay testdata\captures\multiplayer_race_manager_2finishes_1abort.jsonl --speed 2.0`
   - Terminal 2: `npm --prefix web run dev` -> open `http://localhost:5173/live?source=local` and step through heats in the `vd-cli` TUI while watching the live Vue UI update in real time.
