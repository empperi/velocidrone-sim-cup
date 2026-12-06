# Implementation Plan — Track 4: Persistence, Local HTTP/WS Server & Firebase RTDB Sink (`vd-sinks`)

- **Track ID:** `vd_sinks_transport_20261206`
- **Specification:** [spec.md](./spec.md)
- **Target Crate:** `crates/vd-sinks/` ONLY (do not modify root `Cargo.toml`, `vd-types`, or `vd-core`)

> **Orchestrator & Implementing Agent Instructions:**
> - Follow `conductor/workflow.md`, `conductor/linter-configs.md`, `conductor/code_styleguides/general.md`, and `conductor/code_styleguides/rust.md` strictly:
>   - Pure decision functions separated from async I/O shells; max **1 level** of `if`/`match` nesting; **zero `continue` or `break`**.
>   - Use `vd_types::time::{UnixMicros, Clock}` for any time checks (zero raw `SystemTime::now()` or `Instant::now()`).
>   - **Zero inline `#[cfg(test)] mod tests` inside `src/*.rs`**—all tests live in `crates/vd-sinks/tests/*.rs`.
>   - Rust 2024 module layout only (never `mod.rs`).
>   - Concise `///` doc comments on all `pub` items (`missing_docs = "deny"`).
>   - Strictly `LF` (`\n`) line endings.

---

## Phase 1: Sink Errors & Atomic Checkpoint / Export Writer

- [ ] **Task 1.1: Configure `crates/vd-sinks/Cargo.toml` and `src/error.rs`**
  - [ ] Add `vd-types = { workspace = true }`, `serde = { workspace = true }`, `serde_json = { workspace = true }`, `thiserror = { workspace = true }`, `tokio = { workspace = true }`, `tracing = { workspace = true }`, `axum = { version = "0.8", features = ["ws"] }`, `tower-http = { version = "0.6", features = ["cors"] }`, `futures-util = { workspace = true }`, `reqwest = { version = "0.12", default-features = false, features = ["json", "rustls-tls"] }` to `[dependencies]` (and `tempfile = { workspace = true }`, `tokio-tungstenite = { workspace = true }` to `[dev-dependencies]`).
  - [ ] Create `crates/vd-sinks/src/error.rs` defining `SinkError` via `thiserror::Error`.
- [ ] **Task 1.2: Implement `crates/vd-sinks/src/checkpoint.rs`**
  - [ ] Implement `write_json_atomic`, `load_json_checkpoint`, and `write_event_result` using sibling temp file + `sync_all()` + atomic rename.
  - [ ] Write external tests first in `crates/vd-sinks/tests/checkpoint_tests.rs`.
- [ ] **Phase 1 Verification Checkpoint**
  - [ ] Run `cargo fetch` (outside sandbox only if new crates are uncached).
  - [ ] Run `cargo fmt --all -- --check`
  - [ ] Run `cargo clippy -p vd-sinks --all-targets -- -D warnings`
  - [ ] Run `cargo test -p vd-sinks --test checkpoint_tests`

---

## Phase 2: Local `axum` HTTP + WebSocket Server

- [ ] **Task 2.1: Implement `crates/vd-sinks/src/local_ws.rs`**
  - [ ] Define `LiveStateSnapshot`, `LiveFeedMessage`, and `LocalLiveHub` (`update_meta`, `update_bracket`, `update_active_heat`, `snapshot`).
  - [ ] Build `axum` router (`GET /health`, `GET /api/snapshot`, `GET /ws` with initial snapshot replay + live broadcast stream + permissive CORS) and `serve_local_live(addr, hub, shutdown_rx)`.
  - [ ] Write external tests first in `crates/vd-sinks/tests/local_ws_tests.rs` on `127.0.0.1:0`.
- [ ] **Phase 2 Verification Checkpoint**
  - [ ] Run `cargo fmt --all -- --check`
  - [ ] Run `cargo clippy -p vd-sinks --all-targets -- -D warnings`
  - [ ] Run `cargo test -p vd-sinks --test local_ws_tests`

---

## Phase 3: Pure RTDB Coalescer & Firebase REST `PATCH` Publisher

- [ ] **Task 3.1: Implement `crates/vd-sinks/src/firebase.rs` & `src/lib.rs`**
  - [ ] Implement pure `PendingPatches`, `RtdbSubtree`, `RtdbPatch`, and `plan_rtdb_flush` coalescing `/live/active_heat` to `>= 250ms` (`4 Hz` max) while flushing `/live/meta` and `/live/standings_and_bracket` immediately.
  - [ ] Implement `FirebaseRtdbConfig` and async `FirebaseRtdbPublisher` issuing `PATCH` calls via `reqwest` (`rustls-tls`) without logging auth tokens.
  - [ ] Expose clean re-exports in `crates/vd-sinks/src/lib.rs`.
  - [ ] Write unit + in-process `axum` mock HTTP tests first in `crates/vd-sinks/tests/firebase_tests.rs`.
- [ ] **Phase 3 Final Verification & Track Completion Checkpoint**
  - [ ] Run `cargo fmt --all -- --check`
  - [ ] Run `cargo clippy --workspace --all-targets -- -D warnings`
  - [ ] Run `cargo test --workspace`
  - [ ] Verify zero `#[cfg(test)]`, `continue`, `break`, `#[allow(`, or `mod.rs` in `crates/vd-sinks/src/**/*.rs`.
  - [ ] Update `conductor/tracks/vd_sinks_transport_20261206/metadata.json` (`"status": "completed"`) and mark Track 4 `[x]` in `conductor/tracks.md`.
