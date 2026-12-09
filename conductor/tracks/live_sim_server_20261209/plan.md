# Implementation Plan — Track 8: Live Interactive Velocidrone Simulator

- **Track ID:** `live_sim_server_20261209`
- **Specification:** [spec.md](./spec.md)
- **Target Files:** `scripts/sim_common.py`, `scripts/sim_server.py`, `scripts/generate_sim_capture.py`, `scripts/tests/test_sim_server.py`

## Phase 1: Shared Simulation Core & Static Generator Fix

- [x] **Task 1.1: Extract pure simulation core into `scripts/sim_common.py`**
  - [x] Move shared types and pure functions (`CALLSIGNS`, `COLOURS`, `SimPilot`, `PilotProgress`, `generate_pilots`, `chunk_pilots`, `rank_heat_snapshot`, `schedule_pilot_crossings`, `compute_final_sizes`, `seed_finals_rosters`) into `scripts/sim_common.py`.
  - [x] Add unit tests in `scripts/tests/test_sim_server.py` covering pilot generation, chunking, crossing schedules, and bump-up sizing.
- [x] **Task 1.2: Add snapshot parser, roster resolver, fault schedules & actual TT ranking**
  - [x] Implement `parse_live_snapshot`, `LiveSyncState`, `resolve_heat_roster`, fault-modified heat schedule builders (`dnf`, `mismatch`), and actual simulated rolling-3-lap TT ranking helper in `scripts/sim_common.py`.
  - [x] Add unit tests in `scripts/tests/test_sim_server.py` for idle vs. pending-commit detection, active Final lookup, renamed-pilot synthesis, `dnf`/`mismatch` schedule shapes, and TT ranking.
- [x] **Task 1.3: Update `scripts/generate_sim_capture.py` to reuse `sim_common.py`**
  - [x] Refactor `scripts/generate_sim_capture.py` to import shared simulation helpers from `sim_common.py` and rank `--include-finals` by actual simulated TT rolling-3-lap times instead of `base_lap_ms`.
  - [x] Verify existing CLI flags and capture output format remain backwards-compatible.

## Phase 2: Pure-Stdlib RFC 6455 WebSocket Server & Snapshot Poller

- [x] **Task 2.1: Implement pure RFC 6455 handshake and frame codec**
  - [x] Implement `compute_ws_accept_key`, `encode_ws_frame`, and `decode_ws_frame` using Python stdlib (`hashlib`, `base64`, `struct`).
  - [x] Add unit tests covering 7-bit and 16-bit payload lengths, masked/unmasked frames, `Ping`/`Pong`, and `Close` frames.
- [x] **Task 2.2: Implement async WebSocket server (`scripts/sim_server.py`)**
  - [x] Accept Velocidrone clients on `ws://<host>:<port>/velocidrone`, complete RFC 6455 handshake, and emit initial `session` binary JSON frame on connect.
  - [x] Broadcast heat telemetry frames (`racestatus`, `racetype`, `countdown`, `FinishGate`, `racedata`), respond to `Ping` with `Pong`, support clean reconnects, and support forced `disconnect`.
- [x] **Task 2.3: Implement non-blocking HTTP `/api/snapshot` poller & sync state machine**
  - [x] Poll `--vd-api` in background via `asyncio.to_thread` without blocking heat streaming or REPL input, tolerating connection errors while `vd-cli` is starting or restarting.
  - [x] Track phase transitions (`lobbySetup`, `timeTrials`, `bracketPreview`, `finalsRunning`, `eventCompleted`) and expose clear status summaries.

## Phase 3: Interactive REPL, `--auto` Mode, Fault Injection & Verification

- [x] **Task 3.1: Implement async heat streamer with live speed & fault injection**
  - [x] Stream scheduled gate crossings scaled by live-adjustable `--speed`, cancelling cleanly on `abort` (`racestatus: abort` + `race finished`).
  - [x] Support `nonhost` mode (omitting `racestatus` frames) and one-shot `mismatch` / `dnf` fault injection.
- [x] **Task 3.2: Implement interactive stdin REPL & `--auto` runner**
  - [x] Support `<Enter>`/`next`/`go`, `auto [on|off]`, `speed <multiplier>`, `abort`, `mismatch`, `dnf`, `disconnect`, `nonhost [on|off]`, `status`, `help`, and `quit`.
  - [x] Implement `--auto` scheduling with `--auto-delay`, pausing automatically during `lobbySetup`, `bracketPreview`, `heat_pending_commit`, and `eventCompleted`.
- [x] **Task 3.3: Add end-to-end loopback integration tests**
  - [x] Add integration tests in `scripts/tests/test_sim_server.py` running `sim_server` against a mock `/api/snapshot` HTTP server and minimal WebSocket client, verifying TT streaming, `BracketPreview` pause, dynamic `FinalsRunning` roster pickup (including bump-up changes), `abort`, `mismatch`, `dnf`, `nonhost`, and `disconnect`.

## Verification Checkpoint
- [x] `python -m unittest discover -s scripts/tests -v` passes with zero failures.
- [x] `python scripts/generate_sim_capture.py -l 15 -p 8 -t "Test Track" --include-finals -o captures/sim_check.jsonl` succeeds and passes `cargo run -p vd-cli -- inspect captures/sim_check.jsonl` (remove temporary `captures/sim_check.jsonl` afterwards).
- [x] `git status` confirms zero unintended changes to `crates/` or `web/`.

## Manual Smoke-Test Workflow (Two Terminals)
1. Terminal 1 — Start simulator:
   ```powershell
   python scripts/sim_server.py -l 15 -p 10 -t "Stadium GP" --speed 4
   ```
2. Terminal 2 — Run `vd-cli` against the simulator:
   ```powershell
   cargo run -p vd-cli -- run --url ws://127.0.0.1:60003/velocidrone
   ```
3. Press `[P]` in the TUI to start Time Trials, trigger heats (or pass `--auto`), close Time Trials with `[E]`, adjust/confirm the bracket with `[Enter]` in `BracketPreview`, and run Bump-Up Finals heats with live rosters.
