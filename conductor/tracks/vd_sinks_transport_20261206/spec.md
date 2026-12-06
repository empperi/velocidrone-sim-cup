# Specification — Track 4: Persistence, Local HTTP/WS Server & Firebase RTDB Sink (`vd-sinks`)

## 1. Purpose & Parallel Scope Boundary

`crates/vd-sinks` implements all outbound persistence and network transport adapters consuming the canonical `vd_types` snapshot models (`LiveEventMeta`, `LiveBracketState`, `LiveActiveHeat`, `EventResult`):

1. **Atomic Crash-Recovery Checkpoints & Final Event Exports** (`checkpoint.rs`)
2. **Local `axum` HTTP + WebSocket Broadcast Server (`:9000` default)** (`local_ws.rs`) for OBS Browser Source and LAN Race Director screens
3. **Optional Firebase RTDB REST `PATCH` Publisher with 4 Hz Active-Heat Coalescing** (`firebase.rs`)

- **Parallel-Safe Scope:** Edits are strictly confined to `crates/vd-sinks/` (including crate-local `axum`, `tower-http`, `reqwest` with `rustls-tls` in `crates/vd-sinks/Cargo.toml`). Do not modify root `Cargo.toml`, `vd-types`, or `vd-core`.

---

## 2. Functional Scope

### 2.1 Atomic Checkpoint & `EventResult` Writer (`checkpoint.rs`)
- `write_json_atomic<T: Serialize>(path: &Path, value: &T) -> Result<(), SinkError>`:
  - Creates missing parent directories if needed.
  - Writes formatted/compact JSON to a sibling temporary file (`.tmp`), flushes/syncs (`sync_all()`), and atomically renames over `path` so power loss or `Ctrl+C` never leaves a half-written checkpoint.
- `load_json_checkpoint<T: DeserializeOwned>(path: &Path) -> Result<T, SinkError>`:
  - Reads and deserializes a checkpoint cleanly.
- `write_event_result(path: &Path, result: &EventResult) -> Result<(), SinkError>`:
  - Writes pretty-printed `EventResult` JSON atomically for archival in `data/cups/<cup>/races/`.

### 2.2 Local `axum` HTTP & WebSocket Server (`local_ws.rs`)
- Shared in-memory `LiveStateSnapshot` (`meta: Option<LiveEventMeta>`, `bracket: Option<LiveBracketState>`, `active_heat: Option<LiveActiveHeat>`) + `tokio::sync::broadcast::Sender<LiveFeedMessage>` (`#[serde(tag = "type", content = "payload", rename_all = "camelCase")]`: `Meta(LiveEventMeta)`, `Bracket(LiveBracketState)`, `ActiveHeat(Option<LiveActiveHeat>)`).
- Endpoints:
  - `GET /health` -> `200 OK` JSON `{"status":"ok"}`
  - `GET /api/snapshot` -> `200 OK` JSON `LiveStateSnapshot`
  - `GET /ws` -> WebSocket upgrade: immediately replays current `Meta`, `Bracket`, and `ActiveHeat` snapshot to the newly connected client, then streams incremental updates until disconnect or server shutdown.
- CORS enabled (`tower_http::cors::CorsLayer::permissive()`) so Vite dev server (`localhost:5173`) and OBS Browser Source connect cleanly.
- Binds `SocketAddr` (supporting `127.0.0.1:0` ephemeral ports for tests) with graceful `watch::Receiver<bool>` shutdown.

### 2.3 Coalesced Firebase RTDB REST Publisher (`firebase.rs`)
Follows `docs/design.md` Section 6.1 cost/bandwidth guardrails:
- **Pure Coalescing State (`RtdbCoalescer`):**
  - Pure decision function `plan_rtdb_flush(pending: PendingPatches, last_active_heat_sent_at: Option<UnixMicros>, now: UnixMicros, min_interval: Duration) -> (PendingPatches, Option<UnixMicros>, Vec<RtdbPatch>)` (default `min_interval = 250ms` -> max `4 Hz` on `/live/active_heat`, while `/live/meta` and `/live/standings_and_bracket` flush immediately).
- **HTTP REST `PATCH` Client (`FirebaseRtdbPublisher`):**
  - Uses `reqwest::Client` (`rustls-tls` only, zero OpenSSL) to send `PATCH <base_url>/live/<subtree>.json[?auth=<token>]` requests (`meta`, `standings_and_bracket`, `active_heat`).
  - Optional `auth_token: Option<String>` (never logged).
  - Non-blocking background runner draining coalesced updates cleanly without stalling the race engine if Firebase is temporarily unreachable.

---

## 3. Automated Verification Requirements

1. **`checkpoint_tests.rs`:** Atomic write + overwrite + load round-trips in `tempfile::tempdir()`, parent directory creation, and `EventResult` export check.
2. **`local_ws_tests.rs`:** Spin up `axum` server on `127.0.0.1:0`, test `GET /health`, `GET /api/snapshot`, initial snapshot replay on `GET /ws`, live broadcast push of `Meta`/`Bracket`/`ActiveHeat`, and graceful shutdown.
3. **`firebase_tests.rs`:** Pure unit tests for `plan_rtdb_flush` coalescing (`4 Hz` rate limit with `FakeClock`/`UnixMicros`) + integration test using an in-process `axum` mock HTTP server on `127.0.0.1:0` verifying exact `PATCH` paths (`/live/meta.json`, `/live/standings_and_bracket.json`, `/live/active_heat.json`), auth query param handling, and JSON payloads.
