# Velocidrone Simulator Racing Cup Tracker

Automated race management, live telemetry streaming, and multi-round season standings for multiplayer Velocidrone FPV racing events.

- **Race Engine & TUI (`vd-cli`):** Connects directly to Velocidrone's WebSocket telemetry, runs **Time Trials** (best 3 consecutive laps with inclusive fallbacks) and **Bump-Up ("Christmas Tree") Finals**, writes atomic crash-recovery checkpoints, serves a local WebSocket/HTTP feed (`127.0.0.1:9000`), and optionally syncs live heats and finalized cup results to Firebase Realtime Database.
- **Web UI (`web/`):** Zero-SDK Vue 3 + TypeScript dashboard streaming `/live` heat telemetry and `/cups` season championship standings via native `EventSource` SSE, with automatic Firebase Hosting runtime discovery (`/__/firebase/init.json`) and static build-time fallback from `data/cups/`.

---

## How to Host a Race (`vd-cli`)

### 1. Build `vd-cli` (embeds the Web UI & OBS overlay)
```bash
npm --prefix web install
npm --prefix web run build
cargo build --release -p vd-cli
```
The binary is output to `target/release/vd-cli` (`target\release\vd-cli.exe` on Windows) with the Web UI and `/overlay` bundled inside (`rust-embed`, zero Node.js needed at runtime).

### 2. Configure Velocidrone
In Velocidrone on the Race Manager machine (**Options -> Main Settings**):
- Enable **Websocket Communication** (port `60003` by default).
- Disable **Websocket IMU** (high-frequency IMU telemetry is unnecessary and slows parsing).
- Host the multiplayer session as **Race Manager**.

### 3. Run an Event
**Local-only event (local live web dashboard + JSON export):**
```bash
vd-cli run --event-id 01-opening-round --title "Round 1" --track "Football Stadium"
```
When `--url` is omitted, `vd-cli` auto-detects your outbound LAN IPv4 address and connects on port `60003`. Pass `--url ws://127.0.0.1:60003/velocidrone` to target localhost or an explicit host, and add `--no-firebase` if you are already logged in with `vd-cli auth login`.

**Streaming live + auto-publishing results into a Firebase Cup season:**
```bash
# Sign in once on the Race Director machine (saves databaseUrl from /__/firebase/init.json and auto-refreshes ID tokens)
vd-cli auth login --hosting-url https://<your-domain>

vd-cli run \
  --event-id 03-night-heat \
  --title "Round 3 - Night Heat" \
  --track "Football Stadium" \
  --cup-id 2026-demo
```
*(Manage stored credentials with `vd-cli auth status` and `vd-cli auth logout`. Pass `--firebase-url "<rtdb-url>"` to override the saved database URL, or `--no-firebase` on `run`/`resume` for local-only tests while logged in. `replay` stays local-only by default; pass `--firebase` to opt in. For local Firebase RTDB Emulator runs, use `VD_FIREBASE_AUTH=owner`.)*
Optional defaults can also be placed in an untracked `vd-cli.toml` passed via `--config vd-cli.toml`:
```toml
[event]
event_id = "03-night-heat"
title = "Round 3 - Night Heat"
track_name = "Football Stadium"
target_group_size = 4
heats_per_final = 5

[sinks]
local_ws_addr = "127.0.0.1:9000"
firebase_url = "http://127.0.0.1:9005?ns=demo-velocidrone-sim-cup-default-rtdb"
cup_id = "2026-demo"
```

### 4. Race Director TUI Controls
- **`[P]`**: Advance phase (`LobbySetup -> TimeTrials -> Close TT -> Finalize Event`), or confirm in `BracketPreview`.
- **Time Trials & Finals:** `[Space]` commit finished heat, `[F]` force-commit despite roster mismatch (Finals), `[D]` discard & re-run, `[C]` cut running heat short (ranks active pilots by laps/gates), `[R]` remove accidental Time Trial pilots.
- **Bracket Preview:** `[R]` group size picker (`4..6`), `[H]` heats-per-final picker (`1..5`), `[Space]` / `[P]` lock bracket, `[B]` reopen Time Trials.
- **General:** `[Up/Dn]` / `[PgUp/Dn]` scroll tables, `[Q]` quit cleanly.

### 5. Recovery, Cup Publishing & Captures
- **Resume after crash/restart:** `vd-cli resume session_checkpoint.json` (accepts `--cup-id`, `--firebase-url` override, and `--no-firebase`).
- **Publish or seed Cup data manually** (uses the saved `databaseUrl` automatically; pass `--firebase-url "<rtdb-url>"` to override):
  ```bash
  vd-cli cup upsert-config data/cups/2026-demo/cup-config.json
  vd-cli cup publish-race ./event-result-03-night-heat.json --cup-id 2026-demo
  vd-cli cup seed data/cups
  vd-cli cup list
  ```
- **Clear `/live` after a rehearsal or cancelled event:** `vd-cli live clear` *(pass `--firebase-url "<rtdb-url>"` to override)*
- **Manage Firebase Auth session:** `vd-cli auth status` / `vd-cli auth logout`
- **Raw capture & protocol inspection:** `vd-cli capture` and `vd-cli inspect <capture.jsonl>`.

### 6. OBS Broadcast Overlay
`vd-cli` serves the transparent `1920×1080` broadcast overlay directly from its built-in HTTP/WebSocket server with zero extra setup:
- **OBS Browser Source URL:** `http://127.0.0.1:9000/overlay` (Width `1920`, Height `1080`, Custom CSS left default — background is already transparent).
- **Dynamic Broadcast Director (`?scene=auto`, default):** Automatically transitions across event stages from live `vd-cli` telemetry:
  - **Pre-race Countdown (`5..1`):** Centered Race Start card with the upcoming heat's expected grid lineup.
  - **Active Heat:** Left- or right-docked live position tower (`GREEN FLAG · RACING` on launch, then live placements, laps, elapsed race times, split gaps, and `+LAP` / `FINISH!` flashes).
  - **Between Heats / Post-Finals Complete:** Automatically returns to centered **Time Trials Top-10** standings during Time Trials or the centered **Finals & Bump-Up Progression** bracket while Finals are in progress, switches to the **Final Race Standings** view (all participants, points, fastest race lap highlight, and side-by-side Time Trials `3L` + best single lap) as soon as all Finals complete (before Firebase commit), and stays transparent in `LobbySetup` or when offline.
- **Optional URL parameters:**
  - `?scene=auto|hud|bracket|tt|results` — Lock to active-heat HUD only (`hud`), full A–Z Finals progression ladder (`bracket`), Time Trials (`tt`), or Final Race Standings (`results`).
  - `?anchor=left|right` — Dock live heat tower on left (default) or right edge.
  - `?scale=0.5..2.0` — Uniform overlay scale (default `1`).
  - `?demo=1|countdown|tt|finals|results&bg=checker` — Preview any dynamic stage offline (`?demo=1` live heat, `?demo=countdown` pre-race countdown, `?demo=tt` Time Trials leaderboard, `?demo=finals` Finals progression, `?demo=results` Final Race Standings) on a checkerboard transparency grid.
  - `?source=local` / `?ws=ws://...` / `?rtdb=https://...` — Override telemetry transport.

---

## Production Deployment & Site Integration

Production hosting deploys to a dedicated Firebase project via keyless GitHub Actions OIDC, building the web bundle with `VITE_DISABLE_STATIC_CUP_DATA=true` so demo datasets under `data/cups/` are excluded.

- **Deployment Runbook (generic):** [`docs/deployment.md`](./docs/deployment.md) — Firebase project setup, GCP Workload Identity Federation, GitHub `production` environment variables, custom subdomain setup, and `vd-cli` auth notes.
- **FPV Finland Website Integration Contract:** [`docs/fpvfinland-integration.md`](./docs/fpvfinland-integration.md) — read-only RTDB JSON/SSE endpoints, payload schemas, normalization caveats, and canonical deep links for the separate `fpvfinland.fi` repository.

---

## Development

### Tech Stack
- **Rust (Edition 2024 Workspace):** `crates/vd-types` (`ts-rs` TypeScript contract export), `crates/vd-protocol` (WebSocket capture & deterministic `.jsonl` replay), `crates/vd-core` (pure race state machine), `crates/vd-sinks` (atomic checkpoints, Axum HTTP/WS live server, 4 Hz coalesced Firebase RTDB REST client), `crates/vd-cli` (Clap CLI + Ratatui TUI).
- **Frontend (`web/`):** Vue 3 (`<script setup lang="ts">`), Vue Router, Vite, TypeScript, native `EventSource` RTDB SSE adapters with `data/cups/` static fallback.
- **Firebase & Local Simulation:** Firebase Realtime Database + Hosting Emulators (`firebase.json`, `database.rules.json`) and Python interactive simulator (`scripts/sim_server.py`).

### Running Locally for Development
Requires Rust toolchain (`1.85+`), Node.js (`20+`), Java (for Firebase RTDB Emulator), `firebase-tools` (`npm i -g firebase-tools`), and Python `3.10+` (`websockets` package for `scripts/sim_server.py`).

1. **Build the web bundle (used by Firebase Hosting Emulator on `:5000`):**
   ```bash
   npm --prefix web install
   npm --prefix web run build
   ```
2. **Start Firebase Emulators** (RTDB `127.0.0.1:9005`, Hosting `127.0.0.1:5000`, Emulator UI `127.0.0.1:4000`):
   ```bash
   firebase emulators:start
   ```
   *(Port `9005` avoids colliding with `vd-cli`'s local server on `:9000`.)*
3. **Seed demo season data into the RTDB Emulator:**
   ```bash
   # PowerShell: $env:VD_FIREBASE_AUTH = "owner"
   export VD_FIREBASE_AUTH="owner"
   cargo run -p vd-cli -- cup seed data/cups --firebase-url "http://127.0.0.1:9005?ns=demo-velocidrone-sim-cup-default-rtdb"
   ```
4. **Drive telemetry with the interactive Python simulator or capture replay:**
   ```bash
   # Terminal A: interactive mock Velocidrone WebSocket server
   python scripts/sim_server.py --pilots 6

   # Terminal B: live vd-cli connected to simulator + RTDB emulator
   cargo run -p vd-cli -- run \
     --url ws://127.0.0.1:60003/velocidrone \
     --event-id 03-night-heat \
     --title "Round 3 - Night Heat" \
     --firebase-url "http://127.0.0.1:9005?ns=demo-velocidrone-sim-cup-default-rtdb" \
     --cup-id 2026-demo
   ```
   *(Or replay an existing fixture without Python: `cargo run -p vd-cli -- replay testdata/captures/multiplayer_race_manager_2finishes_1abort.jsonl --speed 2.0 --firebase-url ...`.)*
5. **Open the Web UI:**
   - **Hosting Emulator:** `http://127.0.0.1:5000/` (auto-discovers the emulator RTDB via `/__/firebase/init.json`)
   - **Vite HMR dev mode:** copy `web/.env.emulator.example` to `web/.env.emulator.local`, run `npm --prefix web run dev:emulator`, and open `http://127.0.0.1:5173/`.
   - **Local WS feed directly (OBS / offline):** `http://127.0.0.1:5173/live?source=local`

### Quality & Test Gates
```bash
# Rust
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Web
npm --prefix web run lint
npm --prefix web run typecheck
npm --prefix web test -- --run
npm --prefix web run build

# Python simulator tests
python -m unittest discover -s scripts/tests -v
```

### Agentic Development (Conductor Workflow)
This repository uses a specification-driven **Conductor** workflow under `conductor/` with strict modular boundaries, compiler/linter-enforced functional-core / thin-shell architecture, deterministic `.jsonl` capture replay, `ts-rs` Rust-to-TypeScript schema generation, and local Firebase Emulators so AI coding agents can implement and verify changes end to end without launching Velocidrone. See [`AGENTS.md`](./AGENTS.md) and [`conductor/workflow.md`](./conductor/workflow.md) before making orchestrated or subagent changes.
