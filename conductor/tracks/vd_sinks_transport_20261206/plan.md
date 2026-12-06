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

- [x] **Task 1.1: Configure `crates/vd-sinks/Cargo.toml` and `src/error.rs`**
  - [x] Add `vd-types = { workspace = true }`, `serde = { workspace = true }`, `serde_json = { workspace = true }`, `thiserror = { workspace = true }`, `tokio = { workspace = true }`, `tracing = { workspace = true }`, `axum = { version = "0.8", features = ["ws"] }`, `tower-http = { version = "0.6", features = ["cors"] }`, `futures-util = { workspace = true }`, `reqwest = { version = "0.12", default-features = false, features = ["json", "rustls-tls"] }` to `[dependencies]` (and `tempfile = { workspace = true }`, `tokio-tungstenite = { workspace = true }` to `[dev-dependencies]`).
  - [x] Create `crates/vd-sinks/src/error.rs` defining `SinkError` via `thiserror::Error`.
- [x] **Task 1.2: Implement `crates/vd-sinks/src/checkpoint.rs`**
  - [x] Implement `write_json_atomic`, `load_json_checkpoint`, and `write_event_result` using sibling temp file + `sync_all()` + atomic rename.
  - [x] Write external tests first in `crates/vd-sinks/tests/checkpoint_tests.rs`.
- [x] **Phase 1 Verification Checkpoint**
  - [x] Run `cargo fetch` (outside sandbox only if new crates are uncached).
  - [x] Run `cargo fmt --all -- --check`
  - [x] Run `cargo clippy -p vd-sinks --all-targets -- -D warnings`
  - [x] Run `cargo test -p vd-sinks --test checkpoint_tests`

---

## Phase 2: Local `axum` HTTP + WebSocket Server

- [x] **Task 2.1: Implement `crates/vd-sinks/src/local_ws.rs`**
  - [x] Define `LiveStateSnapshot`, `LiveFeedMessage`, and `LocalLiveHub` (`update_meta`, `update_bracket`, `update_active_heat`, `snapshot`).
  - [x] Build `axum` router (`GET /health`, `GET /api/snapshot`, `GET /ws` with initial snapshot replay + live broadcast stream + permissive CORS) and `serve_local_live(addr, hub, shutdown_rx)`.
  - [x] Write external tests first in `crates/vd-sinks/tests/local_ws_tests.rs` on `127.0.0.1:0`.
- [x] **Phase 2 Verification Checkpoint**
  - [x] Run `cargo fmt --all -- --check`
  - [x] Run `cargo clippy -p vd-sinks --all-targets -- -D warnings`
  - [x] Run `cargo test -p vd-sinks --test local_ws_tests`

---

## Phase 3: Pure RTDB Coalescer & Firebase REST `PATCH` Publisher

- [x] **Task 3.1: Implement `crates/vd-sinks/src/firebase.rs` & `src/lib.rs`**
  - [x] Implement pure `PendingPatches`, `RtdbSubtree`, `RtdbPatch`, and `plan_rtdb_flush` coalescing `/live/active_heat` to `>= 250ms` (`4 Hz` max) while flushing `/live/meta` and `/live/standings_and_bracket` immediately.
  - [x] Implement `FirebaseRtdbConfig` and async `FirebaseRtdbPublisher` issuing `PATCH` calls via `reqwest` (`rustls-tls`) without logging auth tokens.
  - [x] Expose clean re-exports in `crates/vd-sinks/src/lib.rs`.
  - [x] Write unit + in-process `axum` mock HTTP tests first in `crates/vd-sinks/tests/firebase_tests.rs`.
- [x] **Phase 3 Final Verification & Track Completion Checkpoint**
  - [x] Run `cargo fmt --all -- --check`
  - [x] Run `cargo clippy --workspace --all-targets -- -D warnings`
  - [x] Run `cargo test --workspace`
  - [x] Verify zero `#[cfg(test)]`, `continue`, `break`, `#[allow(`, or `mod.rs` in `crates/vd-sinks/src/**/*.rs`.
  - [x] Update `conductor/tracks/vd_sinks_transport_20261206/metadata.json` (`"status": "completed"`) and mark Track 4 `[x]` in `conductor/tracks.md`.
