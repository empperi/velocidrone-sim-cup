# Specification — Track 8: Live Interactive Velocidrone Simulator

## 1. Goal & Motivation
Enable realistic end-to-end live testing of `vd-cli run` (Race Director TUI, live WebSocket capture `.jsonl`, local HTTP/WS hub, Vue `/live` tracker, and Firebase RTDB) across both **Time Trials** and **Bump-Up Finals** without needing a live Velocidrone multiplayer lobby.

Pre-baked `.jsonl` files cannot react to real Race Director decisions: Finals rosters depend on actual Time Trial results, `BracketPreview` adjustments (`group_size`, `heats_per_final`, pilot removals/renames), and bump-up winners advancing from lower Finals. Running a local mock Velocidrone WebSocket server that polls `vd-cli`'s own `GET /api/snapshot` endpoint closes this loop so every Finals heat uses the exact live roster from `vd-core`.

## 2. Constraints & Scope
- **Zero Production Footprint:** Lives entirely under `scripts/` (`sim_common.py`, `sim_server.py`, `generate_sim_capture.py`, and `scripts/tests/test_sim_server.py`). Makes **zero** changes to `crates/` or `web/`.
- **Zero Third-Party Python Dependencies:** Uses Python 3.12 standard library only (`asyncio`, `urllib.request`, `hashlib`, `base64`, `struct`, `json`, `unittest`).

## 3. Architecture (Pure Core + Thin Async I/O Shell)

### 3.1 Pure Shared Simulation Core (`scripts/sim_common.py`)
Extracts and shares pure simulation logic from `scripts/generate_sim_capture.py`:
- Pilot & heat generation: `CALLSIGNS`, `COLOURS`, `SimPilot`, `PilotProgress`, `generate_pilots`, `chunk_pilots`, `rank_heat_snapshot`, `schedule_pilot_crossings`, `compute_final_sizes`, `seed_finals_rosters`.
- **Live Snapshot Parser (`parse_live_snapshot(payload)`):** Parses `GET /api/snapshot` JSON into a typed `LiveSyncState` (`phase`, `heat_idle`, `heat_pending_commit`, `active_final_label`, `active_final_index`, `active_final_heats_completed`, `active_final_heats_total`, `active_final_roster`):
  - **Idle detection** (matching `vd-core`'s `to_live_active_heat()`): `heat_idle` is `True` when `activeHeat` is `None`, or when `activeHeat["raceActive"]` is `False` and `len(activeHeat.get("pilots", [])) == 0` and `activeHeat.get("countdown")` is `None`.
  - **Pending-commit detection:** `heat_pending_commit` is `True` when `activeHeat` is not `None`, `activeHeat["raceActive"]` is `False`, and `len(activeHeat.get("pilots", [])) > 0`.
  - **Active Final resolution:** During `finalsRunning`, looks up `activeHeat["finalIndex"]` in `bracket["finals"]` (fallback: highest `finalIndex` where `completed == False`), and reads its `standings` (`pilotName`, `uid`).
- **Roster Resolution (`resolve_heat_roster(...)`):** Maps snapshot `(pilot_name, uid)` pairs back to known `SimPilot` profiles (preserving skill and colour) and synthesizes deterministic `SimPilot` entries if the Race Director renamed or added a pilot in the TUI.
- **Fault-Modified Heat Schedules:**
  - `dnf`: one pilot stops partway through lap 1 and never finishes.
  - `mismatch`: replaces one Finals roster pilot with an unexpected intruder pilot to trigger `DirectorAlert::RosterMismatch`.
- **Actual Simulated TT Ranking Helper:** Computes actual rolling-3-lap Time Trial rankings so `scripts/generate_sim_capture.py --include-finals` seeds Finals from simulated TT times rather than `base_lap_ms`.
- **Pure RFC 6455 Handshake & Frame Codec:** `compute_ws_accept_key`, `encode_ws_frame` (unmasked server binary/pong/close frames), and `decode_ws_frame` (masked client ping/close/text/binary frames, supporting 7-bit and 16-bit payload lengths).

### 3.2 Thin Async Server & CLI (`scripts/sim_server.py`)
1. **Mock Velocidrone WebSocket Server** (`ws://127.0.0.1:60003/velocidrone` by default; configurable `--host` / `--port`):
   - Performs RFC 6455 HTTP upgrade handshake and emits the initial `session` frame immediately on connect.
   - Broadcasts heat frames (`racestatus`, `racetype`, `countdown`, `FinishGate`, `racedata`, `racestatus: race finished`) as WebSocket binary UTF-8 JSON frames matching real Velocidrone.
   - Responds to client `Ping` frames with `Pong`, handles `Close` frames and client disconnects/reconnects cleanly, and supports forced `disconnect`.
2. **Non-Blocking Snapshot Poller** (`--vd-api http://127.0.0.1:9000/api/snapshot` by default):
   - Polls `vd-cli`'s local HTTP `/api/snapshot` endpoint via `asyncio.to_thread(urllib.request.urlopen, ...)`, tolerating `vd-cli` not running yet or restarting.
3. **CLI Options:**
   - `-l / --lap-seconds` (default `15.0`)
   - `-p / --pilots` (default `10`)
   - `-t / --track` (default `"Sim Cup Track"`)
   - `-g / --group-size` (default `4`)
   - `--tt-rounds` (default `2`)
   - `--laps` (default `3`)
   - `--gates` (default `12`)
   - `--speed` (default `4.0`)
   - `--host` (default `127.0.0.1`)
   - `--port` (default `60003`)
   - `--vd-api` (default `http://127.0.0.1:9000/api/snapshot`)
   - `--auto` (flag; auto-advance heats after `--auto-delay`)
   - `--auto-delay` (default `2.0` seconds)
   - `--seed` (default `42`)
4. **Interactive Pacing, `--auto` Mode & Fault Injection:**
   - **Default interactive mode:** Prints clear readiness prompts (e.g. `[TT 1/6 ready]`, `[BracketPreview — confirm in TUI]`, `[B-Final Heat 1/2: Apex, Echo, ... ready]`) and starts the next heat on `<Enter>` / `next` / `go`.
   - **`--auto` mode (and `auto on`/`auto off`):** Automatically starts the next heat after `--auto-delay` once a client is connected, `heat_idle == True`, and either `phase == "timeTrials"` with remaining scheduled TT heats or `phase == "finalsRunning"` with an unfinished active Final. Automatically pauses on `lobbySetup`, `bracketPreview`, `heat_pending_commit`, and `eventCompleted`.
   - **Interactive REPL commands** (usable between or during heats):
     - `<Enter>` / `next` / `go`: start next heat
     - `auto [on|off]`: toggle auto-advance
     - `speed <multiplier>`: change live playback speed multiplier (`> 0`)
     - `abort`: abort the currently running heat mid-flight (`racestatus: abort` + `race finished`)
     - `mismatch`: arm one-shot Finals roster-mismatch fault for the next heat
     - `dnf`: arm one-shot DNF fault for the next heat
     - `disconnect`: drop active WebSocket connection(s) immediately
     - `nonhost [on|off]`: toggle non-host mode (omit `racestatus` frames)
     - `status`: print synced `vd-cli` phase, active Final, roster, TT progress, speed, and armed faults
     - `help` / `quit`: show commands or shut down cleanly

## 4. Verification & Acceptance Criteria
- `python -m unittest discover -s scripts/tests -v` passes all unit and end-to-end loopback integration tests (covering TT heat streaming, `BracketPreview` pause, dynamic `FinalsRunning` roster pickup including bump-ups, `abort`, `mismatch`, `dnf`, `nonhost`, and `disconnect`).
- `scripts/generate_sim_capture.py` remains backwards-compatible, seeds `--include-finals` from actual simulated TT rankings, and produces valid `.jsonl` captures verified with `vd-cli inspect`.
- Manual smoke-test command pair documented in `plan.md` works cleanly with `vd-cli run --url ws://127.0.0.1:60003/velocidrone`.
