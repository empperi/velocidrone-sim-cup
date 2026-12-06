# Velocidrone Simulator Racing Cup Tracker — System Design Document

## 1. Purpose & Design Goals

The **Velocidrone Simulator Racing Cup Tracker** automates race management, live spectator tracking, broadcast overlays, and season-long cup standings for multiplayer Velocidrone FPV racing events.

### Core Design Principles
1. **Local CLI as Single Source of Truth:** A local, environment-agnostic Rust application ingests Velocidrone's WebSocket telemetry, enforces race rules, assists the Race Director via an interactive Terminal UI (TUI), and emits structured state to pluggable outputs.
2. **Environment-Agnostic Race Tooling vs. Repo-Driven Cup Standings:** The Rust CLI manages a **single race event** without coupling to GitHub, Firebase Hosting, or season rules—making it reusable by any Race Director locally or on a headless server. Multi-race **Cup Standings** live in the Git repository and compile into pure static HTML via GitHub Actions.
3. **Near-Zero Cloud Cost:** Live web updates use subtree-scoped `PATCH` writes to Firebase Realtime Database (staying within the Blaze plan's daily no-cost allowance for typical `<100` viewer events), while Cup Standings and historical race pages are served as 100% static assets from Firebase Hosting's CDN with zero runtime database reads.
4. **Agentic-First Testability:** Every raw WebSocket frame from Velocidrone is recorded verbatim with microsecond timestamps to append-only `.jsonl` capture files. A deterministic replay engine and compiler-enforced Rust-to-TypeScript schema generation allow semi-autonomous coding agents to build, verify, and iterate on all components without launching Velocidrone.

---

## 2. High-Level System Architecture

```mermaid
flowchart TD
    VD["Velocidrone Simulator (Race Manager Host)<br/>Local/LAN WebSocket Server"]

    subgraph CLI["Rust CLI Application (Local or Headless Server)"]
        INGEST["WS Consumer / JSONL Replayer"]
        RAWLOG[("raw_capture.jsonl<br/>Append-only Ground Truth")]
        CORE["Pure Race Engine & State Machine<br/>(Time Trials + Bump-Up Finals)"]
        TUI["Ratatui Race Director TUI<br/>(Hotkeys, Alerts, Overrides)"]
        CKPT[("session_checkpoint.json<br/>Crash Recovery + Final Export")]
        LOCALWS["Built-in Axum HTTP + WS Server<br/>(:9000)"]
        CLOUDSINK["Optional Cloud Publisher<br/>(Debounced REST PATCH)"]

        INGEST --> RAWLOG
        INGEST --> CORE
        TUI <-->|"Commands / State"| CORE
        CORE --> CKPT
        CORE --> LOCALWS
        CORE --> CLOUDSINK
    end

    VD -->|"ws://host:60003/..."| INGEST

    subgraph BROADCAST["Local Stream Setup (Future Phase)"]
        OBS["OBS Studio Browser Source<br/>(/overlay?source=local)"]
    end

    LOCALWS -->|"Unthrottled Local WS"| OBS

    subgraph CLOUD["Firebase & GitHub Infrastructure"]
        GH["GitHub Repository<br/>(data/cups/*/races/*.json)"]
        GHA["GitHub Actions CI/CD<br/>(Build-time Cup Aggregation + Vite SSG)"]
        RTDB[("Firebase Realtime DB<br/>(/live/meta, /bracket, /active_heat)")]
        FH["Firebase Hosting CDN<br/>(Static HTML/JS/CSS)"]
    end

    CKPT -.->|"Commit event-result.json"| GH
    GH --> GHA
    GHA -->|"Deploy Static Site"| FH
    CLOUDSINK -->|"HTTPS REST PATCH"| RTDB

    subgraph VIEWERS["Public Web Viewers (Vue 3 App)"]
        LIVEVIEW["Live Race View (/live)"]
        CUPVIEW["Cup Standings & Archive (/, /races/:id)<br/>Pure Static HTML — Zero DB Reads"]
    end

    FH --> LIVEVIEW
    FH --> CUPVIEW
    RTDB -->|"WebSocket Push"| LIVEVIEW
```

### Monorepo Directory Structure

Keeping all packages in a single repository guarantees atomic schema synchronization across Rust and TypeScript while still publishing a standalone, cloud-agnostic CLI binary:

```text
velocidrone-sim-cup/
├── Cargo.toml                  # Rust workspace root
├── crates/
│   ├── vd-types/               # Canonical domain & export types (+ ts-rs TS generation)
│   ├── vd-protocol/            # Velocidrone WS frames, JSONL recorder & deterministic replayer
│   ├── vd-core/                # Pure synchronous state machine (Time Trials, Finals, Scoring)
│   ├── vd-sinks/               # Checkpoint writer, Local WS server, Firebase RTDB REST sink
│   └── vd-cli/                 # Binary entrypoints (run, capture, replay) + Ratatui TUI
├── web/                        # Vue 3 + Vite + TypeScript frontend
│   ├── src/
│   │   ├── generated/          # Auto-generated TypeScript types from crates/vd-types
│   │   ├── adapters/           # FirebaseRtdbAdapter, LocalWsAdapter, ReplayMockAdapter
│   │   ├── cup-aggregator/     # Build-time multi-race Cup Standings calculator
│   │   ├── views/              # LiveRaceView, CupStandingsView, RaceDetailView, ObsOverlayView
│   │   └── components/         # Animated leaderboards, bump-up brackets, split tables
├── data/
│   └── cups/                   # Committed Cup configs & completed race JSON exports
│       └── 2027-winter/
│           ├── cup-config.json
│           └── races/
│               └── 01-opening-round.json
└── testdata/
    └── captures/               # Real & synthetic .jsonl Velocidrone event streams for tests
```

---

## 3. Domain Rules & Race Format Specification

### 3.1 Event Lifecycle State Machine

```mermaid
stateDiagram-v2
    [*] --> LobbySetup
    LobbySetup --> TimeTrials: RD Starts Time Trials
    TimeTrials --> TimeTrials: Heat Run / Lap Recorded / Heat Cut
    TimeTrials --> BracketPreview: RD Closes Time Trials
    BracketPreview --> TimeTrials: RD Reopens Time Trials
    BracketPreview --> FinalsRunning: RD Confirms Seeding & Group Size N
    FinalsRunning --> FinalsRunning: Heat Accepted / Heat Discarded (Roster Mismatch or False Start)
    FinalsRunning --> FinalsRunning: Final Completed (Top K Bump Up to Next Final)
    FinalsRunning --> EventCompleted: A-Final Completed & Confirmed
    EventCompleted --> [*]: Export event-result.json
```

### 3.2 Phase 1: Live Time Trials (Practice & Seeding)
- **Execution:** Pilots fly live multi-pilot heats (up to Velocidrone's lobby limit, typically up to 10 simultaneous pilots) on a newly revealed track. Pilots may fly across **any number of heats/attempts** until the Race Director closes Time Trials in the TUI.
- **Participant Discovery:** Any pilot who records a gate/lap split during Time Trials is automatically added to the active participant roster. Passive spectators are ignored. The RD can manually remove an accidental participant (e.g., if a non-competing host spawned briefly) before locking the bracket.
- **Primary Qualifying Metric:** Fastest **3 consecutive laps** completed within a **single heat attempt**:
  $$\text{Best3Consecutive}(p) = \min_{h \in \text{Heats}} \min_{i \ge 1} \left( L_{h,i} + L_{h,i+1} + L_{h,i+2} \right)$$
- **Inclusive Fallback Ranking (`<3` Consecutive Laps):** Newcomers who fail to complete 3 consecutive laps are **never excluded from Finals**. They are placed below all 3-lap qualifiers in strict deterministic order:
  1. Best **2 consecutive laps** within a single heat (`ASC`).
  2. Best **single lap** time (`ASC`).
  3. Furthest **gate count** reached in a single heat (`DESC`), breaking ties by earliest timestamp (`ASC`).
- **Strict Total Order:** Every participating pilot receives a unique `time_trial_rank` in `1..P`. If an exact millisecond tie occurs, whoever set the time earlier in the session wins the higher rank.

### 3.3 Phase 2: Bump-Up ("Christmas Tree") Finals Seeding

Let:
- $P$ = total qualifying participants from Time Trials.
- $N$ = target pilots per Final (configurable `4..6`; sensible default: $N = 4$ when $P \le 12$, $N = 6$ when $P > 12$).
- $K = \lfloor N / 2 \rfloor$ = number of pilots advancing ("bumping up") from each lower Final to the next Final above it.
- $S = N - K = \lceil N / 2 \rceil$ = number of direct Time Trial seeds pre-slotted into each upper Final.

#### Exact Partitioning & Remainder Rule
To avoid running a lowest Final that eliminates only 1 pilot:
1. **Small Field Case ($P \le N + 1$):** All $P$ pilots enter a single **A-Final** directly (no lower bump-up finals needed).
2. **Multi-Final Case ($P > N + 1$):**
   - Each upper Final (A-Final, B-Final, ...) receives $S$ direct Time Trial seeds from fastest to slowest (`#1..#S` into A-Final, `#(S+1)..#2S` into B-Final, etc.).
   - The **first chronological Final** (lowest letter, e.g., D-Final) receives all remaining $R$ slowest pilots, chosen uniquely so that:
     $$R \in [K + 2,\; N + 1]$$
   - Because $(N + 1) - (K + 2) + 1 = N - K = S$, **every integer pilot count $P > N + 1$ has a unique partition** satisfying this bound:
     - If dividing evenly into a new Final would leave $R = K + 1$ (dropping only $1$ pilot), that Final is merged into the preceding Final, oversizing the first Final by at most 1 pilot ($R = N + 1$, dropping $N + 1 - K$ pilots).
     - Otherwise ($R \ge K + 2$, dropping $\ge 2$ pilots), the additional Final is created with $R$ pilots.

| Target $N$ | Advance $K$ | Direct Seeds $S$ | First (Lowest) Final Size $R$ | Example ($P = 7$) | Example ($P = 10$) | Example ($P = 11$) |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **$N = 4$** | $2$ | $2$ | $4$ or $5$ | A(2) + **B(5)** | A(2) + B(2) + **C(4)** + ... *(P=8: C(4), P=10: D(4))* | A(2)+B(2)+C(2)+**D(5)** |
| **$N = 5$** | $2$ | $3$ | $4$, $5$, or $6$ | A(3) + **B(4)** | A(3) + B(3) + **C(4)** | A(3) + B(3) + **C(5)** |
| **$N = 6$** | $3$ | $3$ | $5$, $6$, or $7$ | **A(7)** | A(3) + **B(7)** | A(3) + B(3) + **C(5)** |

> [!TIP]
> During `BracketPreview`, the TUI displays the generated A–Z Finals tree and lets the Race Director toggle $N$ (e.g., between 4, 5, and 6) or manually adjust pilots before locking the bracket.

### 3.4 Phase 3: Finals Execution, Heat Scoring & Tie-Breakers
- **Execution Order:** Finals run chronologically from lowest letter (e.g., D-Final) up to **A-Final**.
- **Heats per Final:** Configurable `1..5` heats per Final (default: **5 heats**; A-Final and lower Finals can share the default or be overridden per-event in config/TUI).
- **Heat Points Table:** Configurable descending array, defaulting to:
  - `1st = 10`, `2nd = 8`, `3rd = 6`, `4th = 4`, `5th = 2`, `6th+ = 0`
  - **DNS (Did Not Start):** If an assigned pilot never spawns/starts in an accepted heat, they receive **0 points** for that heat.
- **Heat Cut Short / Unfinished Pilots:**
  - Finished pilots (completed all required race laps, typically 3 laps) are ordered by Velocidrone finish order / total race time (`ASC`).
  - If the RD cuts a heat short while one or more active pilots are still on track, unfinished active pilots are ranked immediately behind finished pilots ordered by:
    1. Completed laps (`DESC`)
    2. Gates passed in current lap (`DESC`)
    3. Timestamp of last passed gate (`ASC`)
  - Ranked active pilots receive the standard positional points for that placement.
- **Final Standings & Tie-Breaking:**
  - A pilot's Final score is the sum of their points across all completed heats in that Final.
  - **Tie-Breaker:** Any tie in total Final points is broken strictly by **Time Trial Rank** (`time_trial_rank ASC` — faster qualifier wins). Because `time_trial_rank` is strictly unique, ties are guaranteed impossible after tie-breaking.
- **Advancement & Elimination:**
  - Top $K$ pilots from the completed Final automatically populate the bump-up slots of the next higher Final.
  - Remaining pilots in that Final are eliminated and receive their permanent **Overall Event Rank**.
- **Spectator Handling & Roster Mismatch Protection:**
  - Passive spectators connected to the lobby who do not emit active flight/gate telemetry in the heat are ignored.
  - If a Final heat starts with **unexpected active pilots** (not in the current Final's roster) or **missing expected pilots**, the TUI immediately raises a high-visibility **Roster Mismatch Alert**.
  - Default action on mismatch is **Discard Heat** so the lobby can be corrected and re-run; the RD also has an explicit **Force Accept (Ignore Unexpected / Mark Missing DNS)** option for legitimate drop-outs.

### 3.5 Phase 4: Overall Event Classification & Cup Standings
- **Overall Event Classification (`1..P`):**
  - Ranks `1..size(A)` are the final standings of **A-Final**.
  - Next ranks are eliminated pilots of **B-Final** (positions `K+1..size(B)`), followed by eliminated pilots of **C-Final**, down to the lowest Final.
- **Season Cup Standings (`cup-config.json`):**
  - Computed at static-site build time across all race exports in `data/cups/<cup-id>/races/*.json`.
  - Configurable `points_by_overall_rank` array (e.g., `[25, 20, 16, 13, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1]` with configurable participation floor points such as `1` or `0`).
  - Optional `drop_worst_n_races` (e.g., best 5 of 6 rounds count) and optional `bonuses` (e.g., `time_trial_first_points: 1`), kept disabled/`0` by default unless configured.
  - Season tie-breakers: (1) Total counted Cup points `DESC`, (2) Most 1st-place event finishes (then 2nd, 3rd...) `DESC`, (3) Most recent race result `ASC`.

---

## 4. Component Design: Rust CLI (`crates/*`)

### 4.1 Crate Responsibilities

| Crate | I/O Allowed? | Responsibility |
| :--- | :--- | :--- |
| `vd-types` | None | Serializable structs for live snapshots, live heat deltas, finalized `EventResult`, and `ts-rs` bindings exporting `.ts` interfaces into `web/src/generated/`. |
| `vd-protocol` | Async File/WS | Connects to Velocidrone WS (`tokio-tungstenite`), appends raw frames to `.jsonl` (`timestamp_us`, `direction`, `raw_text`), parses known message variants defensively (preserving unknown fields), and provides a deterministic `ReplayStream` (`--speed 1.0`, `--speed 20.0`, `--instant`). |
| `vd-core` | **None (Pure)** | Deterministic state reducer: `apply_protocol_event(&mut self, ts, event)` and `apply_command(&mut self, cmd) -> EngineOutput`. Emits structured `StateDiff`s and `DirectorAlert`s. 100% unit-testable without network, filesystem, or terminal. |
| `vd-sinks` | Async Net/Disk | Consumes `StateDiff`s: (1) atomic `session_checkpoint.json` writer after every state transition for instant crash recovery, (2) `axum` local HTTP/WS server for OBS overlay & local monitor, (3) optional Firebase RTDB REST publisher. |
| `vd-cli` | Terminal / OS | CLI argument/config parsing (`clap` + TOML config) and `ratatui` + `crossterm` Race Director TUI. |

### 4.2 Race Director TUI Workflow & Ergonomics

Designed for zero command typing during live races, compatible with Windows PowerShell, macOS, Linux, and headless SSH sessions:

- **Top Status Bar:** Velocidrone WS connection indicator (`CONNECTED ws://192.168.1.50:60003`), Recording file status, Cloud Sink status (`RTDB OK` / `LOCAL ONLY`), Current Event Phase (`FINAL C — HEAT 2/5`).
- **Left Pane (Context-Aware Primary View):**
  - *During Time Trials:* Live heat lap tracker + scrolling overall Time Trial leaderboard (`Rank | Pilot | Best 3-Lap | Best Lap | Runs`).
  - *During Finals:* Expected pilot call-out banner (`ON GRID NOW: Alice, Bob, Charlie, Dave`), live active heat gate/lap progress, and current Final points table (`Heat 1..5` columns + `Total` + `Bump-Up Cutoff` line).
- **Right Pane:** Overall Finals Progression Ladder (A–Z Finals bracket showing pre-seeded pilots and bumped-up slots) + Event Log / Roster Mismatch Warnings.
- **Single-Key Context Actions (with confirmation modal on destructive actions):**
  - `[Space]` Accept / Commit completed heat (or auto-stage with `[D]` to discard if false start)
  - `[D]` Discard current/last heat & re-run
  - `[C]` Cut current heat short (rank remaining active pilots by laps/gates)
  - `[P]` Advance Phase (e.g., Close Time Trials → Preview Finals Bracket → Lock Finals → Export Final Event JSON)
  - `[R]` Roster / Pilot Override menu (rename alias, remove accidental spectator in Time Trials, mark DNS)

> [!IMPORTANT]
> **Crash & Disconnect Resilience:** Every accepted heat and RD action is atomically written to `session_checkpoint.json`. Starting the CLI with `vd-cli resume session_checkpoint.json` restores the exact bracket, scores, and phase immediately. If Velocidrone restarts mid-event, `vd-protocol` automatically reconnects with exponential backoff without losing session state.

---

## 5. Component Design: Vue 3 Web App & OBS Overlay (`web/`)

### 5.1 Technology Choices
- **Framework:** Vue 3 (`<script setup lang="ts">`) + Vite + TypeScript.
- **Why Vue 3:** Fine-grained reactivity maps cleanly onto incoming subtree patches (`/live/active_heat` updates re-render only active pilot rows), and built-in `<TransitionGroup>` provides smooth FLIP row reordering animations on both the live web page and OBS stream overlay without heavy animation dependencies.
- **Data Transport Abstraction (`RaceFeedAdapter`):**
  ```ts
  export interface RaceFeedAdapter {
    subscribe(callbacks: {
      onMeta: (meta: LiveEventMeta) => void;
      onBracket: (bracket: LiveBracketState) => void;
      onActiveHeat: (heat: LiveActiveHeat | null) => void;
      onConnectionChange: (connected: boolean) => void;
    }): () => void;
  }
  ```
  - `FirebaseRtdbAdapter`: Uses lightweight Firebase Modular SDK (or EventSource/WS) for `/live` on the public site.
  - `LocalWebSocketAdapter`: Connects to `ws://<host>:9000/ws` for OBS Browser Source and local LAN Race Director screens.

### 5.2 Application Views & Build Outputs

1. **Cup Standings & Historical Race Archive (`/` and `/races/:raceSlug`) — Pure Static Build:**
   - At `vite build` time, a TypeScript build step reads `data/cups/<season>/cup-config.json` and all `races/*.json`, validates them against the generated schema, computes season totals, drop-scores, and head-to-head stats, and pre-renders static HTML + static JSON payloads.
   - Zero Firebase RTDB connections are opened when browsing standings or past race results.
2. **Live Event Page (`/live`):**
   - Displays current phase, active heat live leaderboard (laps, last lap time, gap to leader / bump-up cutoff), Time Trial standings, and interactive A–Z Finals bracket.
   - Gracefully shows an "Event Offline — View Latest Cup Standings" state when no live race is active.
3. **OBS Broadcast Overlay (`/overlay` — Future Track Ready From Day 1):**
   - Transparent background (`background: transparent`), designed for a standard `1920x1080` OBS Browser Source pointed at `http://127.0.0.1:9000/overlay`.
   - Compact broadcast HUD: upper-left heat badge (`B-FINAL | HEAT 4/5`), animated position tower with live split deltas, and post-heat points/bump-up summary card.
   - Static `/overlay` bundle can be embedded directly into the Rust CLI binary (`rust-embed`) so streamers need **zero Node.js setup**—just run `vd-cli` and add `http://127.0.0.1:9000/overlay` in OBS.

---

## 6. Cloud Infrastructure, Security & Cost Control

### 6.1 Firebase Realtime Database Layout & Bandwidth Optimization

Instead of overwriting a single large JSON document on every gate pass, the CLI writes to three decoupled RTDB subtrees:

| RTDB Path | Payload Size | Update Cadence | Purpose |
| :--- | :--- | :--- | :--- |
| `/live/meta` | `~0.5 KB` | Phase changes only (~5–10x/event) | Event title, track name, current phase, active/offline status, server timestamp. |
| `/live/standings_and_bracket` | `~4–8 KB` | End of each heat (~40x/event) | Full Time Trial table, A–Z Finals rosters, heat-by-heat points matrix. |
| `/live/active_heat` | `~0.8–1.5 KB` | Gate/lap events, coalesced max `4 Hz` | Only the 4–10 pilots currently flying: current lap, gate index, last lap, gap. |

**Blaze Plan Cost Estimate (3-Hour Race Event):**
- **Storage:** `<20 KB` stored → **\$0.00** (Blaze includes 1 GB free).
- **Downloads (50 concurrent viewers for 3 full hours):**
  - ~3,000 coalesced `/live/active_heat` updates × `1 KB` × 50 viewers = `~150 MB`
  - ~45 `/live/standings_and_bracket` updates × `6 KB` × 50 viewers = `~13.5 MB`
  - **Total event egress:** `~165 MB` → **\$0.00** (fits inside Blaze's ~333 MB/day pro-rated free allowance from the 10 GB/month tier).
- **Viral Spike Scenario (500 concurrent viewers for 3 full hours):** `~1.65 GB` → **~\$1.30** total.

### 6.2 Security & Billing Guardrails
1. **RTDB Security Rules:**
   - Public read (`".read": true`) restricted strictly to `/live`.
   - Writes (`".write"`) restricted to an authenticated service/custom UID (using a Google Service Account OAuth2 token or Firebase Auth REST token configured locally by the Race Director in an untracked `vd-cli.toml` / env var).
   - Schema validation rules in RTDB rejecting payloads larger than `64 KB` to prevent accidental misuse.
2. **GCP Budget Alert:** Configure a Google Cloud Billing Budget Alert at **\$5.00/month** (with email notifications at 50%, 90%, and 100%).
3. **CI/CD Pipelines (GitHub Actions):**
   - `ci.yml`: Runs `cargo test --workspace`, verifies `ts-rs` TypeScript bindings have zero uncommitted diff, runs `npm test` & `npm run build` in `web/`.
   - `deploy-hosting.yml`: Triggered on push to `main` affecting `web/**` or `data/**`; builds static Cup Standings + `/live` SPA and deploys to Firebase Hosting.
   - `release-cli.yml`: Triggered on version tags `v*`; compiles standalone `vd-cli` binaries (Windows `.exe`, Linux, macOS) with embedded `/overlay` assets.

---

## 7. Agentic Development & Conductor Track Strategy

To maximize semi-autonomous coding reliability when splitting this design into Conductor tracks:

> [!NOTE]
> **Why Discovery Comes First:** Velocidrone's WebSocket protocol is community-reverse-engineered rather than formally versioned. Capturing real sessions into `.jsonl` files in the very first track eliminates protocol guesswork for every downstream track.

### Staged Execution Flow for Future Conductor Tracks

1. **Stage 1 — Protocol Spike & Ground-Truth Capture (`vd-protocol` skeleton + `capture` CLI):**
   - Minimal Rust CLI that connects to `ws://<host>:<port>`, logs raw WebSocket frames with timestamps to `.jsonl`, and prints live frame summaries.
   - **Human-in-the-loop milestone:** You run a quick Velocidrone lobby check (Time Trial laps, heat start/finish/abort, passive spectator connected) and commit/save the captured `.jsonl` fixtures + a documented `docs/velocidrone-protocol.md` specification.
2. **Stage 2 — Canonical Types & Deterministic Core Engine (`vd-types` + `vd-core`):**
   - Pure Rust implementation of Time Trials, `floor(N/2)` Bump-Up Finals seeding with the `[K+2, N+1]` first-final rule, heat scoring, cut-heat gate ranking, roster mismatch detection, and `ts-rs` TypeScript type generation.
   - Verified 100% autonomously via unit tests, property tests (testing bracket math for every $P \in 1..60$ and $N \in 4..6$), and `.jsonl` replay tests.
3. **Stage 3 — Race Director TUI, Crash Recovery & Replay Harness (`vd-cli` + `vd-sinks` local):**
   - `ratatui` interface, atomic `session_checkpoint.json` resume, `event-result.json` export, and `vd-cli replay <file.jsonl>` interactive/automated testing mode.
4. **Stage 4 — Firebase RTDB Publisher & Vue 3 Live Race View (`vd-sinks` cloud + `web` `/live`):**
   - Subtree diff/coalescing REST publisher in Rust + Vue 3 live race tracker using `RaceFeedAdapter` (testable locally against `vd-cli replay` via `LocalWebSocketAdapter` before touching Firebase).
5. **Stage 5 — Cup Standings Static Generator & GitHub Actions Deployment (`web` SSG + `data/`):**
   - Build-time multi-race Cup aggregator, season standings UI, past race bracket drill-down pages, and Firebase Hosting CI/CD workflow.
6. **Stage 6 (Deferred / Stretch) — OBS Broadcast Overlay (`web` `/overlay` + `axum` static embed):**
   - Transparent broadcast graphics driven by the already-built local WebSocket server.
