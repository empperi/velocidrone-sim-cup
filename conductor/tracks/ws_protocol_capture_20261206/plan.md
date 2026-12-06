# Implementation Plan — Track 1: Velocidrone WebSocket Protocol Capture & Workspace Skeleton

- **Track ID:** `ws_protocol_capture_20261206`
- **Specification:** [spec.md](./spec.md)
- **Target Crates:** Root `Cargo.toml`, `crates/vd-types` (`time` & `Clock` foundation), `crates/vd-core` (stub), `crates/vd-sinks` (stub), `crates/vd-protocol` (full), `crates/vd-cli` (`capture` & `inspect`)

> **Orchestrator & Implementing Agent Instructions:**
> - Follow `conductor/workflow.md`, `conductor/linter-configs.md`, `conductor/code_styleguides/general.md`, and `conductor/code_styleguides/rust.md` strictly:
>   - Pure functions by default; max **1 level** of `if`/`match` nesting; **zero `continue` or `break`**.
>   - Never pass raw `u64` for time—use `vd_types::time::{UnixMicros, ElapsedMicros, Clock, SystemClock, FakeClock}`.
>   - **Zero inline `#[cfg(test)] mod tests` inside `src/*.rs`**—place all tests in separate files under `crates/<crate>/tests/` using Rust 2024 module conventions (never `mod.rs`).
>   - Concise IDE-focused `///` doc comments on all `pub` items (`missing_docs = "deny"`); *why*-only inline comments with zero git history; Fakes over mocks.
> - Execute phases and tasks sequentially. Update checkboxes (`[ ]` → `[~]` → `[x]`) as you progress. Keep all file line endings strictly `LF` (`\n`).
> - Do **not** create a `web/` directory or implement domain race rules (`RaceState`, `TimeTrials`, `ratatui` TUI) in this track.

---

## Phase 1: Cargo Workspace Skeleton, Lints & Typed `Clock` Foundation

Establish the 5-crate Cargo workspace with strict workspace lints (`conductor/linter-configs.md`) and build the shared `UnixMicros` / `Clock` abstraction in `vd-types` so wall-clock access is confined to a single struct across the entire codebase.

- [x] **Task 1.1: Create root `Cargo.toml` workspace manifest**
  - [x] Configure `[workspace]` with `resolver = "3"` and `members = ["crates/vd-types", "crates/vd-protocol", "crates/vd-core", "crates/vd-sinks", "crates/vd-cli"]`.
  - [x] Define `[workspace.package]` (`version = "0.1.0"`, `edition = "2024"`, `rust-version = "1.85"`, `license = "MIT OR Apache-2.0"`).
  - [x] Copy the exact `[workspace.lints.rust]` and `[workspace.lints.clippy]` blocks from `conductor/linter-configs.md` (pair with existing root `rustfmt.toml` and `clippy.toml`).
  - [x] Declare shared `[workspace.dependencies]`:
    - `anyhow = "1"`
    - `base64 = "0.22"`
    - `chrono = { version = "0.4", default-features = false, features = ["std"] }` *(note: omit `"clock"` feature so `chrono::Utc::now()` isn't even compiled in!)*
    - `clap = { version = "4", features = ["derive"] }`
    - `futures-util = "0.3"`
    - `serde = { version = "1", features = ["derive"] }`
    - `serde_json = "1"`
    - `thiserror = "2"`
    - `tokio = { version = "1", features = ["rt-multi-thread", "macros", "net", "io-util", "io-std", "fs", "sync", "time", "signal"] }`
    - `tokio-tungstenite = { version = "0.26", default-features = false, features = ["connect", "handshake"] }`
    - `tracing = "0.1"`
    - `tracing-subscriber = { version = "0.3", features = ["env-filter", "fmt"] }`
    - `url = "2"`
    - Internal crates: `vd-types = { path = "crates/vd-types" }`, `vd-protocol = { path = "crates/vd-protocol" }`
    - Dev-only: `tempfile = "3"`
- [x] **Task 1.2: Implement `vd-types::time` (`UnixMicros`, `ElapsedMicros`, `Clock`, `SystemClock`, `FakeClock`) and initialize remaining crate skeletons**
  - [x] Create `crates/vd-types` (`[lints] workspace = true`) with `src/lib.rs` and `src/time.rs`:
    - `#[derive(..., Serialize, Deserialize)] #[serde(transparent)] pub struct UnixMicros(u64)` and `pub struct ElapsedMicros(u64)` with pure helper methods (`from_micros`, `as_micros`, `elapsed_since(start: UnixMicros) -> ElapsedMicros` via saturating subtraction, `as_duration(&self) -> Duration`).
    - `pub trait Clock: Send + Sync { fn now(&self) -> UnixMicros; }`
    - `pub struct SystemClock;` implementing `Clock`—the **only** site in the repository annotated with `#[expect(clippy::disallowed_methods, reason = "SystemClock is the sole wall-clock implementation")]`.
    - `pub struct FakeClock` (thread-safe via `AtomicU64`) providing `new(initial: UnixMicros)`, `set(ts: UnixMicros)`, and `advance(delta: Duration)` for deterministic behavioral tests across all crates.
  - [x] Write external unit tests in `crates/vd-types/tests/time_tests.rs` verifying `UnixMicros` transparent JSON serialization, saturating `elapsed_since`, `FakeClock` advancement, and `SystemClock::now()` returning a plausible post-2025 timestamp.
  - [x] Create minimal compiling library stubs for `crates/vd-core` and `crates/vd-sinks` (`[lints] workspace = true` + documented `src/lib.rs`).
  - [x] Create initial `crates/vd-protocol` (`src/lib.rs`) and `crates/vd-cli` (`src/lib.rs` + thin `src/main.rs`) skeletons inheriting `[lints] workspace = true`.
- [x] **Phase 1 Verification Checkpoint**
  - [x] Run `cargo fetch` (requesting network/unsandboxed execution only if crates are not cached locally).
  - [x] Run `cargo fmt --all -- --check`
  - [x] Run `cargo clippy --workspace --all-targets -- -D warnings`
  - [x] Run `cargo test --workspace`

---

## Phase 2: Ground-Truth `.jsonl` Envelope, Writer, Reader & Replay Foundation (`crates/vd-protocol`)

Implement the lossless `.jsonl` persistence format and deterministic replay pacing primitives inside `vd-protocol` with tests in `crates/vd-protocol/tests/`.

- [~] **Task 2.1: Define `CaptureRecord`, `CaptureEvent`, and `ProtocolError`**
  - [ ] Create `crates/vd-protocol/src/error.rs` defining `ProtocolError` via `thiserror::Error` (covering I/O errors, line-numbered JSON errors, unsupported schema version, invalid WebSocket URL, LAN IP auto-detection failure, invalid replay speed factor, and WebSocket transport errors).
  - [ ] Create `crates/vd-protocol/src/envelope.rs` implementing:
    - `pub const CAPTURE_SCHEMA_VERSION: u8 = 1;`
    - `pub struct CaptureRecord { pub v: u8, pub seq: u64, pub ts_unix_us: UnixMicros, pub elapsed_us: ElapsedMicros, pub event: CaptureEvent }`
    - `pub enum CaptureEvent` internally tagged with `#[serde(tag = "kind", rename_all = "snake_case")]`:
      - `SessionStarted { target_url: String, cli_version: String }`
      - `Connected { remote_addr: String }`
      - `WsText { raw: String }`
      - `WsBinary { base64: String }` (with pure `from_bytes` / `decode_bytes` helpers using `base64::engine::general_purpose::STANDARD`)
      - `Marker { note: String }`
      - `Disconnected { reason: String }`
      - `SessionEnded { total_frames: u64 }`
    - Pure record builder function `build_record(seq: u64, session_start: UnixMicros, now: UnixMicros, event: CaptureEvent) -> CaptureRecord`.
  - [ ] **Tests first (`crates/vd-protocol/tests/envelope_tests.rs`):** Verify exact serialized JSON wire format matching `spec.md` Section 3.2, verbatim `raw` string preservation (including malformed JSON strings and Unicode pilot names), binary base64 round-trip, and schema version `v != 1` rejection.
- [~] **Task 2.2: Implement `CaptureWriter` and resilient `CaptureReader`**
  - [ ] Create `crates/vd-protocol/src/storage.rs`:
    - `CaptureWriter<W, C>` parameterized over `W: tokio::io::AsyncWrite + Unpin` and `C: Clock`: samples `clock.now()`, delegates record construction to `build_record`, writes single-line JSON + `\n`, and **calls `flush().await` on every record** (plus `create_file` auto-creating parent dirs and `sync_file` on shutdown).
    - `CaptureReader<R: std::io::BufRead>` (and `open_file`): streaming iterator yielding typed read items without `continue`/`break`, skipping whitespace-only lines cleanly, reporting exact 1-based line numbers on mid-file parse errors, and surfacing a `TruncatedTrailingLine` outcome if a crash-interrupted final line lacks a valid JSON closing token while preserving all preceding records.
  - [ ] **Tests first (`crates/vd-protocol/tests/storage_tests.rs`):** Using `FakeClock` and in-memory buffers / `tempfile::tempdir()`, verify multi-record write/read round-trips, `seq` and `elapsed_us` progression, parent directory creation, line-numbered mid-file error reporting, and truncated final line recovery.
- [~] **Task 2.3: Implement deterministic `ReplayStream` foundation**
  - [ ] Create `crates/vd-protocol/src/replay.rs` defining `ReplaySpeed` (`Instant` | `Factor(f64)` parsed via `ReplaySpeed::from_factor(f64) -> Result<Self, ProtocolError>` rejecting `<= 0.0`, `NaN`, infinite values), pure `compute_replay_delay(prev: ElapsedMicros, next: ElapsedMicros, speed: ReplaySpeed) -> Duration`, and async `ReplayStream` pacing records via `tokio::time::sleep`.
  - [ ] **Tests first (`crates/vd-protocol/tests/replay_tests.rs`):** Verify pure `compute_replay_delay` math and async virtual-clock pacing (`#[tokio::test(start_paused = true)]`) at `1.0x`, `10.0x`, and `Instant`.
- [ ] **Phase 2 Verification Checkpoint**
  - [ ] Run `cargo fmt --all -- --check`
  - [ ] Run `cargo clippy --workspace --all-targets -- -D warnings`
  - [ ] Run `cargo test -p vd-protocol`

---

## Phase 3: LAN IP Resolution, Pure IMU Rate Evaluator & Live Capture Session (`crates/vd-protocol`)

Implement Velocidrone network target discovery, pure IMU rate-window math, and the auto-reconnecting WebSocket capture engine without `break`/`continue` loops.

- [x] **Task 2.1: Define `CaptureRecord`, `CaptureEvent`, and `ProtocolError`**
  - [x] Create `crates/vd-protocol/src/error.rs` defining `ProtocolError` via `thiserror::Error` (covering I/O errors, line-numbered JSON errors, unsupported schema version, invalid WebSocket URL, LAN IP auto-detection failure, invalid replay speed factor, and WebSocket transport errors).
  - [x] Create `crates/vd-protocol/src/envelope.rs` implementing:
    - `pub const CAPTURE_SCHEMA_VERSION: u8 = 1;`
    - `pub struct CaptureRecord { pub v: u8, pub seq: u64, pub ts_unix_us: UnixMicros, pub elapsed_us: ElapsedMicros, pub event: CaptureEvent }`
    - `pub enum CaptureEvent` internally tagged with `#[serde(tag = "kind", rename_all = "snake_case")]`:
      - `SessionStarted { target_url: String, cli_version: String }`
      - `Connected { remote_addr: String }`
      - `WsText { raw: String }`
      - `WsBinary { base64: String }` (with pure `from_bytes` / `decode_bytes` helpers using `base64::engine::general_purpose::STANDARD`)
      - `Marker { note: String }`
      - `Disconnected { reason: String }`
      - `SessionEnded { total_frames: u64 }`
    - Pure record builder function `build_record(seq: u64, session_start: UnixMicros, now: UnixMicros, event: CaptureEvent) -> CaptureRecord`.
  - [x] **Tests first (`crates/vd-protocol/tests/envelope_tests.rs`):** Verify exact serialized JSON wire format matching `spec.md` Section 3.2, verbatim `raw` string preservation (including malformed JSON strings and Unicode pilot names), binary base64 round-trip, and schema version `v != 1` rejection.
- [x] **Task 2.2: Implement `CaptureWriter` and resilient `CaptureReader`**
  - [x] Create `crates/vd-protocol/src/storage.rs`:
    - `CaptureWriter<W, C>` parameterized over `W: tokio::io::AsyncWrite + Unpin` and `C: Clock`: samples `clock.now()`, delegates record construction to `build_record`, writes single-line JSON + `\n`, and **calls `flush().await` on every record** (plus `create_file` auto-creating parent dirs and `sync_file` on shutdown).
    - `CaptureReader<R: std::io::BufRead>` (and `open_file`): streaming iterator yielding typed read items without `continue`/`break`, reporting exact 1-based line numbers on mid-file parse errors, and surfacing a `TruncatedTrailingLine` outcome if a crash-interrupted final line lacks a valid JSON closing token while preserving all preceding records.
  - [x] **Tests first (`crates/vd-protocol/tests/storage_tests.rs`):** Using `FakeClock` and in-memory buffers / `tempfile::tempdir()`, verify multi-record write/read round-trips, `seq` and `elapsed_us` progression, parent directory creation, line-numbered mid-file error reporting, and truncated final line recovery.
- [x] **Task 2.3: Implement deterministic `ReplayStream` foundation**
  - [x] Create `crates/vd-protocol/src/replay.rs` defining `ReplaySpeed` (`Instant` | `Factor(f64)` parsed via `ReplaySpeed::from_factor(f64) -> Result<Self, ProtocolError>` rejecting `<= 0.0`, `NaN`, infinite values), pure `compute_replay_delay(prev: ElapsedMicros, next: ElapsedMicros, speed: ReplaySpeed) -> Duration`, and async `ReplayStream` pacing records via `tokio::time::sleep`.
  - [x] **Tests first (`crates/vd-protocol/tests/replay_tests.rs`):** Verify pure `compute_replay_delay` math and async virtual-clock pacing (`#[tokio::test(start_paused = true)]`) at `1.0x`, `10.0x`, and `Instant`.
- [x] **Phase 2 Verification Checkpoint**
  - [x] Run `cargo fmt --all -- --check`
  - [x] Run `cargo clippy --workspace --all-targets -- -D warnings`
  - [x] Run `cargo test -p vd-protocol`

---

## Phase 3: LAN IP Resolution, Pure IMU Rate Evaluator & Live Capture Session (`crates/vd-protocol`)

Implement Velocidrone network target discovery, pure IMU rate-window math, and the auto-reconnecting WebSocket capture engine without `break`/`continue` loops.

- [x] **Task 3.1: Implement target URL resolver and pure `RateWindow` evaluator**
  - [x] Create `crates/vd-protocol/src/net.rs`:
    - `resolve_target_url(explicit_url: Option<&str>, port: u16) -> Result<url::Url, ProtocolError>` (plus `resolve_target_url_with(explicit_url, port, detect_lan_ip_fn)` so tests inject a pure IP-provider closure):
      - Validates `ws`/`wss` scheme and non-empty host when `explicit_url` is supplied.
      - Otherwise detects primary outbound LAN IPv4 via zero-packet UDP routing lookup (`UdpSocket::bind("0.0.0.0:0")` → `.connect("198.51.100.1:80")` → `.local_addr()`), rejects unspecified (`0.0.0.0`) and loopback (`127.0.0.0/8`) addresses, and returns `ws://<ip>:<port>`.
  - [x] Create `crates/vd-protocol/src/rate_monitor.rs`:
    - Pure immutable value transition `evaluate_frame_rate(window: &RateWindow, config: RateMonitorConfig, frame_ts: UnixMicros) -> (RateWindow, Option<f64>)` (`window = 2s`, `threshold = 25.0 Hz`, `cooldown = 30s`), returning `Some(measured_hz)` only when sustained frame rate exceeds `25.0 Hz` outside cooldown.
  - [x] **Tests first (`crates/vd-protocol/tests/net_and_rate_tests.rs`):** Test URL resolution, loopback rejection via injected detector closure, short burst below window vs. sustained >25 Hz warning trigger, and 30s warning cooldown.
- [x] **Task 3.2: Implement `CaptureSession` via decomposed step functions**
  - [x] Create `crates/vd-protocol/src/capture.rs`:
    - Define `CaptureConfig`, `CaptureSummary`, and `CaptureNotification` (`SessionStarted`, `Connecting`, `Connected`, `ConnectFailed`, `FrameCaptured`, `MarkerRecorded`, `HighFrameRateWarning`, `Disconnected`, `SessionEnded`).
    - Decompose session execution into small, single-responsibility functions (max 1 level of conditional nesting, **zero `break`/`continue`**):
      - Pure `truncate_preview(raw: &str, max_chars: usize) -> String` truncating safely on UTF-8 `.chars()` boundaries.
      - Single-connection driver `drive_active_socket(...) -> Result<SocketOutcome, ProtocolError>` (`SocketOutcome::PeerDisconnected(String)` | `SocketOutcome::ShutdownRequested`) multiplexing one connected WebSocket stream, `marker_rx`, and `shutdown_rx`.
      - Reconnect wait helper `wait_before_reconnect(...) -> ReconnectStep` handling markers and immediate shutdown while waiting `retry_interval`.
      - Top-level `run_capture_session(config, clock, marker_rx, shutdown_rx, notify_tx)` writing `SessionStarted` (and `initial_marker` if provided) immediately before dialing, driving connection attempts while active, sending a bounded (`250ms` timeout) polite WS close frame on shutdown, writing `SessionEnded`, syncing disk, and returning `CaptureSummary`.
  - [x] **Tests first (`crates/vd-protocol/tests/capture_integration_tests.rs`):**
    - Bind a real `tokio::net::TcpListener` on `127.0.0.1:0` and inject `FakeClock`.
    - Verify initial marker recording before accept, client #1 receiving JSON text, non-JSON text, and binary payload, server socket drop → automatic reconnect #2 → UTF-8 multi-byte JSON payload (`"Ässä"`), live marker injection, and clean `shutdown_rx` termination.
    - Read back the written `.jsonl` file with `CaptureReader` and assert exact event sequence (`seq` `0..=10`), deterministic `FakeClock` timestamps, and `total_frames == 4`.
- [x] **Phase 3 Verification Checkpoint**
  - [x] Run `cargo fmt --all -- --check`
  - [x] Run `cargo clippy --workspace --all-targets -- -D warnings`
  - [x] Run `cargo test -p vd-protocol`

---

## Phase 4: Offline Protocol Inspector & JSON Shape Fingerprinter (`crates/vd-protocol`)

Build the pure structural JSON shape analyzer and Markdown report formatter.

- [x] **Task 4.1: Implement pure recursive JSON shape fingerprinter**
  - [x] Create `crates/vd-protocol/src/inspect.rs` (splitting `inspect/shape.rs` and `inspect/report.rs` using modern non-`mod.rs` layout if helpful to keep files concise):
    - Pure `fingerprint_json_shape(value: &serde_json::Value) -> String`:
      - `Null` → `"null"`, `Bool` → `"bool"`, `Number` → `"int"` (`is_i64() || is_u64()`) or `"float"`, `String` → `"string"`
      - `Array(items)`: `[]` → `"[]"`, otherwise sorted deduplicated element shapes `"[<shape1> | <shape2>]"`
      - `Object(map)`: lexicographically sorted keys `"{key1: <shape1>, key2: <shape2>}"`
  - [x] **Tests first (`crates/vd-protocol/tests/inspect_tests.rs`):** Verify key-order invariance, array element deduplication, `int` vs. `float` distinction, nested objects, and empty collections.
- [x] **Task 4.2: Implement `inspect_capture_file` & pure Markdown renderer**
  - [x] Aggregate `CaptureReader` records via pure accumulator transitions (`fold_record_into_stats`) computing session start UTC (`chrono::DateTime::from_timestamp_micros`), duration, connect/disconnect counts, valid-JSON vs. non-JSON `ws_text` counts, `ws_binary` count, average & peak 1-second frame rate, truncated-tail warning flag, `+MM:SS.mmm` marker timeline, and frequency-sorted JSON shapes with pretty-printed first sample payloads.
  - [x] Implement pure `render_markdown_report(report: &InspectionReport) -> String` and re-export cleanly from `crates/vd-protocol/src/lib.rs`.
  - [x] **Tests first (`crates/vd-protocol/tests/inspect_tests.rs`):** Assert full `InspectionReport` fields and rendered Markdown sections on a multi-shape fixture including markers, binary frames, non-JSON text, and a truncated final line.
- [x] **Phase 4 Verification Checkpoint**
  - [x] Run `cargo fmt --all -- --check`
  - [x] Run `cargo clippy --workspace --all-targets -- -D warnings`
  - [x] Run `cargo test -p vd-protocol`

---

## Phase 5: `vd-cli` Subcommands (`capture` & `inspect`) & End-to-End Verification

Expose CLI parsing and formatting via `crates/vd-cli/src/lib.rs` with a thin `src/main.rs` entrypoint and external end-to-end tests in `crates/vd-cli/tests/`.

- [x] **Task 5.1: Implement `clap` CLI definitions & pure filename/output formatters (`crates/vd-cli`)**
  - [x] Define `Cli`, `Commands::Capture`, and `Commands::Inspect` in `crates/vd-cli/src/cli.rs`:
    - `capture`: `--url <URL>` (conflicts with `--port`), `--port <u16>` (`60003`), `--output <PATH>`, `--retry-ms <u64>` (`2000`), `--note <STRING>`, `--verbose`
    - `inspect`: positional `path: PathBuf`, `--dump-report <PATH>`
  - [x] Implement pure `default_capture_path(now: UnixMicros) -> PathBuf` (`captures/capture-<YYYYMMDD-HHMMSS>.jsonl` via `chrono::DateTime::from_timestamp_micros`—zero wall-clock calls) and pure notification-to-line formatters (`format_notification(...) -> Option<String>`) emitting the Velocidrone troubleshooting hint on `consecutive_failures == 3` and the IMU warning banner on `HighFrameRateWarning`.
- [x] **Task 5.2: Wire thin async command shells & `main.rs` (`crates/vd-cli`)**
  - [x] Wire `run_capture` using `SystemClock`:
    - Spawn async `stdin` line reader forwarding non-empty trimmed lines to `marker_tx`; on `EOF` (`Ok(None)`), exit only the `stdin` task without cancelling the capture session.
    - Trigger `shutdown_tx.send(true)` on `tokio::signal::ctrl_c()` and print final capture summary on completion.
  - [x] Wire `run_inspect` printing the rendered report to `stdout` and optionally writing `--dump-report`.
  - [x] Keep `crates/vd-cli/src/main.rs` as a minimal ~10-line entrypoint calling `vd_cli::run_from_env().await`.
- [x] **Task 5.3: Write external CLI tests (`crates/vd-cli/tests/cli_tests.rs`)**
  - [x] Test pure `default_capture_path(UnixMicros)`, `format_notification` (120-char truncation vs. `--verbose`, 3rd failure hint, IMU warning), `clap` `--url`/`--port` conflict rejection, missing inspect file error handling, and end-to-end `inspect --dump-report` execution on a temporary `.jsonl` file.
- [x] **Phase 5 Final Verification & Track Completion Checkpoint**
  - [x] Run `cargo fmt --all -- --check`
  - [x] Run `cargo clippy --workspace --all-targets -- -D warnings`
  - [x] Run `cargo test --workspace`
  - [x] Run `cargo build --release -p vd-cli`
  - [x] Verify zero `#[cfg(test)]` blocks exist inside `crates/*/src/**/*.rs` and zero `continue`/`break` statements exist across `crates/*/src/**/*.rs`.
  - [x] Update `conductor/tracks/ws_protocol_capture_20261206/metadata.json` (`"status": "completed"`, current ISO-8601 `"updated_at"`).
  - [x] Mark `ws_protocol_capture_20261206` as `[x]` in `conductor/tracks.md`.
