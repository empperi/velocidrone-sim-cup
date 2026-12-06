# Specification — Track 1: Velocidrone WebSocket Protocol Capture & Workspace Skeleton

## 1. Why This Track Comes First

Before building the race state machine, TUI, or web frontend—and before unleashing multiple coding agents in parallel—we need two things in place:

1. **Real, Lossless Velocidrone Ground-Truth Data:** Velocidrone's WebSocket interface is not formally documented or versioned by its developers; community consumers reverse-engineer its JSON messages (`racedata`, `racestatus`, pilot lists, etc.). Rather than guessing exact field names, spectator behavior, or race-abort quirks, Track 1 gives you a rock-solid `vd-cli capture` & `vd-cli inspect` tool so you can record real Velocidrone sessions into `.jsonl` files. Those files become the permanent ground-truth fixtures for autonomous testing in every future track.
2. **Conflict-Free Workspace Layout for Future Parallel Agents:** If multiple agents start on an empty repository later, they will collide on root manifests (`Cargo.toml`, workspace dependencies, directory creation). Track 1 initializes the full 5-crate Rust Cargo workspace (`vd-types`, `vd-protocol`, `vd-core`, `vd-sinks`, `vd-cli`) up front—implementing `vd-protocol` and `vd-cli`'s capture/inspect modes now, while leaving `vd-types`, `vd-core`, and `vd-sinks` as clean compiling stubs so future parallel tracks can work inside isolated crate directories without merge conflicts.

---

## 2. Known Velocidrone Quirks Accounted For in This Spec

Community reverse-engineering of Velocidrone's WebSocket server highlights three practical pitfalls we want `vd-cli capture` to handle gracefully out of the box:

1. **LAN IP Binding (Not `127.0.0.1`):** On local machines, Velocidrone typically binds its WebSocket server to the machine's **active LAN IPv4 interface** (e.g., `192.168.1.50:60003`), *not* `127.0.0.1`. Connecting to `ws://127.0.0.1:60003` often fails with `Connection Refused` even on the same PC.
   - **Our handling:** When `--url` is omitted, `vd-cli capture` automatically detects the machine's primary outbound LAN IPv4 address (using a zero-packet local UDP routing lookup, without requiring internet access) and targets `ws://<detected-lan-ip>:60003`, while still allowing an explicit `--url ws://<host>:<port>[/<path>]` for headless/remote Race Director setups or non-default ports.
2. **Lobby Transitions & Simulator Startup Order:** A Race Director may start `vd-cli capture` *before* launching Velocidrone or entering a multiplayer lobby, or Velocidrone may drop/reset the socket when changing tracks.
   - **Our handling:** `vd-cli capture` runs an automatic connection/reconnection loop (with configurable retry interval, default `2s`) instead of exiting on connection failure or disconnect, recording every connect/disconnect transition inside the same `.jsonl` session file until the user presses `Ctrl+C`.
3. **Accidental High-Frequency IMU Telemetry:** Velocidrone has two settings under *Options → Main Settings*: *Websocket Communication* (race/timing events—what we want) and *Websocket IMU* (high-frequency flight controller attitude/gyro data—which we do **not** want).
   - **Our handling:** Still record frames faithfully, keep terminal output concise (truncating long lines), and emit a clear terminal warning if sustained frame rates exceed `25 msg/sec` suggesting the user check whether *Websocket IMU* was accidentally enabled.

---

## 3. Functional Scope

### 3.1 Cargo Workspace Skeleton
Initialize the root `Cargo.toml` workspace with shared `[workspace.package]` and `[workspace.dependencies]`, containing all five planned crates:
- `crates/vd-protocol` — **Implemented in Track 1** (capture envelope types, `.jsonl` writer/reader, resilient WS client, offline protocol inspector, and deterministic replay reader foundation).
- `crates/vd-cli` — **Implemented in Track 1** (`capture` and `inspect` subcommands via `clap`; no `ratatui` TUI yet).
- `crates/vd-types` — Minimal compiling library stub (`pub mod placeholder` or crate doc comment only) ready for Track 2.
- `crates/vd-core` — Minimal compiling library stub ready for parallel engine track.
- `crates/vd-sinks` — Minimal compiling library stub ready for parallel sinks track.

### 3.2 Ground-Truth `.jsonl` Envelope Format
Every line written to a `.jsonl` capture file is a self-contained UTF-8 JSON object terminated by `\n` and **flushed immediately** to disk so `Ctrl+C` or crashes never lose buffered events:

```jsonc
{"v":1,"seq":0,"ts_unix_us":1796556000123456,"elapsed_us":0,"event":{"kind":"session_started","target_url":"ws://192.168.1.42:60003","cli_version":"0.1.0"}}
{"v":1,"seq":1,"ts_unix_us":1796556001200100,"elapsed_us":1076644,"event":{"kind":"connected","remote_addr":"192.168.1.42:60003"}}
{"v":1,"seq":2,"ts_unix_us":1796556005410220,"elapsed_us":5286764,"event":{"kind":"marker","note":"starting 3-lap heat with 1 spectator"}}
{"v":1,"seq":3,"ts_unix_us":1796556008900000,"elapsed_us":8776544,"event":{"kind":"ws_text","raw":"{\"racestatus\":{\"raceAction\":\"start\"}}"}}
{"v":1,"seq":4,"ts_unix_us":1796556090000000,"elapsed_us":89876544,"event":{"kind":"disconnected","reason":"EOF / peer closed socket"}}
```

**Why store `"raw"` as an unparsed string inside `ws_text`?**
- Preserves exact byte-for-byte text sent by Velocidrone (field ordering, float formatting, duplicate keys, or even malformed/non-JSON strings) with zero risk of `serde` dropping unknown fields or failing deserialization mid-race.
- Binary WebSocket frames (if Velocidrone ever emits one) are preserved losslessly as `{"kind":"ws_binary","base64":"..."}`.

### 3.3 Subcommand 1: `vd-cli capture`
**Usage examples:**
```text
vd-cli capture
vd-cli capture --url ws://192.168.1.50:60003 --output captures/tt-test.jsonl
vd-cli capture --port 60003 --note "initial protocol discovery session"
```

**Behavior & Operator Experience:**
1. Resolves target WebSocket URL (`--url` if provided; otherwise `ws://<auto-detected-lan-ip>:<port>` with default port `60003`, falling back with a clear actionable error if LAN IP cannot be inferred).
2. Creates parent directories if needed and opens output file (`captures/capture-<UTC-YYYYMMDD-HHMMSS>.jsonl` by default, or `--output <path>`).
3. Prints a clear startup banner showing target URL, output `.jsonl` path, and two one-line hints:
   - *"Type any note + Enter at any time to insert a timestamped marker into the capture."*
   - *"Press Ctrl+C to stop recording cleanly."*
   - If connection attempts fail repeatedly (e.g., first 3 attempts), prints a non-spammy troubleshooting tip reminding the user to enable **Websocket Communication** in Velocidrone (*Options → Main Settings*), act as **Race Manager**, and verify LAN IP/port.
4. **Live Stdin Marker Injection:** Reads lines asynchronously from `stdin`. Whenever you type text (e.g., `aborting race mid-lap`) and press `Enter`, it immediately writes a `"kind": "marker"` event at that exact timestamp into the `.jsonl` file and echoes `[MARKER #N recorded]` to the terminal.
5. **Live Frame Preview:** Prints a compact timestamped one-line summary for each received frame (e.g., `+00:08.776 [TEXT #1 42B] {"racestatus":{"raceAction":"start"}}`, truncated cleanly to ~120 chars unless `--verbose` is passed).
6. **Graceful `Ctrl+C` Shutdown:** Catches `SIGINT` (`Ctrl+C`), appends a `"kind": "session_ended"` record, flushes/syncs the file, and prints total elapsed time, frames captured, and exact output file path.

### 3.4 Subcommand 2: `vd-cli inspect <path.jsonl>`
**Usage examples:**
```text
vd-cli inspect captures/tt-test.jsonl
vd-cli inspect captures/tt-test.jsonl --dump-report docs/velocidrone-protocol-report.md
```

**Behavior:**
Reads a `.jsonl` capture file offline and generates a structured **Protocol Discovery Summary** (printed to stdout and optionally saved as Markdown via `--dump-report`):
1. **Session Overview:** Capture start time, duration, target URL, connect/disconnect counts, total `ws_text` / `ws_binary` frames, peak and average frame rate, and chronological list of all human `marker` notes with relative timestamps.
2. **JSON Message Shape Inventory:** Parses each `ws_text` payload as generic `serde_json::Value`:
   - Counts valid JSON vs. non-JSON text frames.
   - Fingerprints structural JSON "shapes" recursively (top-level keys + nested field key/type signatures, replacing array elements with representative element shapes) so we immediately see every distinct message variant Velocidrone emitted, how many times each variant appeared, and **one pretty-printed real example payload** for each distinct shape.

---

## 4. Explicit Out-of-Scope Boundaries (Deferred to Later Tracks)

To keep Track 1 crisp and safe for a lesser implementation model:
- **No domain parsing or race rules yet:** Do not guess `RaceState`, Time Trial math, or Bump-Up Finals structs in `vd-types` or `vd-core`. Domain types will be designed in Track 2 directly from the real `.jsonl` shapes discovered using Track 1.
- **No `ratatui` TUI yet:** `vd-cli` uses plain scrolling terminal output + line-based `stdin` markers in Track 1 so terminal raw-mode handling doesn't complicate basic protocol capture.
- **No local HTTP/WS server, Firebase RTDB sink, or `web/` directory yet:** Those belong to separate downstream tracks.

---

## 5. Automated Verification Requirements (For the Implementing Agent)

Because the coding agent will not have Velocidrone installed, `plan.md` will require automated tests in `crates/vd-protocol` and `crates/vd-cli` covering:
1. **Round-trip `.jsonl` Serialization & Immediate Flush:** Every `CaptureRecord` variant (`session_started`, `connected`, `ws_text`, `ws_binary`, `marker`, `disconnected`, `session_ended`) round-trips losslessly.
2. **In-Process Mock WebSocket Server Test:** Spins up a real `tokio-tungstenite` server on `127.0.0.1:0` (ephemeral port), connects the capture client, sends sample JSON text frames, binary frames, and non-JSON text, drops the server socket, spins up a replacement listener on the same port to verify **automatic reconnection**, injects simulated marker events, stops cleanly, and asserts the exact sequence of `.jsonl` records on disk.
3. **Offline Inspector Test:** Feeds a synthetic multi-shape `.jsonl` fixture into the inspector and verifies accurate frame counts, marker timeline extraction, non-JSON counting, and structural JSON shape grouping.
4. **High-Rate IMU Warning Detection:** Verifies rate-tracker logic triggers the IMU warning flag when >25 frames/sec arrive over a rolling window without dropping any frames.

---

## 6. Post-Implementation Human Field-Test Playbook

Once the agent completes Track 1 and `cargo build --release` produces `vd-cli`, here is the 10-minute Velocidrone test session you can run (using live `Enter` markers!) to give us complete ground truth for the rest of the project:

1. Enable **Websocket Communication** in Velocidrone (*Options → Main Settings*, keeping *Websocket IMU* off) and start `vd-cli capture --output captures/discovery-01.jsonl`.
2. **Scenario A (Single-Pilot 3+ Lap Run):** Type marker `start solo 4 laps`, start a race, fly 4 complete laps (so we see gate splits, holeshot/Lap 1 vs Lap 2..4 formatting, and finish events).
3. **Scenario B (False Start / Abort):** Type marker `start and abort`, start a heat, pass 1–2 gates, and abort/restart the race as Race Manager.
4. **Scenario C (Cut Heat Short):** Type marker `cut heat mid-lap`, start a heat, fly 1 lap + 2 gates, and end/stop the race before completing all laps.
5. **Scenario D (Multi-Pilot + Passive Spectator, if available):** Type marker `multi pilot or spectator lobby`, observe what Velocidrone emits on lobby join vs. grid spawn vs. spectator idle.
6. Press `Ctrl+C`, then run `vd-cli inspect captures/discovery-01.jsonl --dump-report docs/velocidrone-protocol-samples.md`.
