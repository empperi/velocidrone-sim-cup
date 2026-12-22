# Specification: Velocidrone WebSocket Keep-Alive

## 1. Problem & Root Cause

Real Velocidrone WebSocket captures in this repository (`capture-20261206-*.jsonl`, `capture-20261212-140253.jsonl`, and `capture-20261219-180132.jsonl`) consistently disconnect **exactly 80.000 seconds** (±1–3 ms) after every `connected` event with:

```text
WebSocket protocol error: Connection reset without closing handshake
```

This happens even mid-heat while `racedata` frames are actively streaming from Velocidrone. It does not reproduce against `scripts/sim_server.py` (`127.0.0.1:60003`).

**Root cause:** `vd-protocol` (`crates/vd-protocol/src/capture.rs`) only reads from the WebSocket (`ws_stream.next()`) and never transmits any client-to-server keep-alive frame. Velocidrone's WebSocket server resets any client socket that sends nothing for 80 seconds, creating a 2-second reconnect blind spot every 80 seconds where a finish-gate pass or `race finished` event can be dropped.

## 2. Keep-Alive Protocol Contract

- Velocidrone's WebSocket command protocol uses JSON envelopes (`{"command": "startrace"}`, `{"command": "abortrace"}`, `{"command": "lock"}`, etc., as confirmed in `vikibaarathi/rh-velocidrone`).
- Velocidrone's desktop release notes (17 April 2026) explicitly added a `"ping"` command for keep-alives intended to be sent every **5 seconds** without causing Unity log error messages or in-game stutters.
- Default keep-alive payload: `{"command":"ping"}` sent as a WebSocket text frame (`Message::Text`).
- Default interval: `5000 ms` (`Duration::from_secs(5)`).
- Setting `keepalive_ms = 0` (or `keepalive_interval: None` / `Duration::ZERO`) disables keep-alives cleanly for diagnostics or compatibility.

## 3. `vd-protocol` Changes

Files: `crates/vd-protocol/src/capture.rs`, `crates/vd-protocol/src/lib.rs`

1. Export constants and pure helpers:
   - `pub const DEFAULT_KEEPALIVE_INTERVAL: Duration = Duration::from_secs(5);`
   - `pub const VELOCIDRONE_PING_COMMAND: &str = r#"{"command":"ping"}"#;`
   - `pub fn effective_keepalive_interval(interval: Option<Duration>) -> Option<Duration>` — returns `None` for `None` or `Duration::ZERO`, otherwise `Some(duration)`.
   - `pub fn build_keepalive_message() -> String` — returns `VELOCIDRONE_PING_COMMAND.to_owned()`.
2. Extend `CaptureConfig`:
   - Add `pub keepalive_interval: Option<Duration>` (callers default to `Some(DEFAULT_KEEPALIVE_INTERVAL)`).
3. Periodic send in `drive_active_socket` / `step_active_socket`:
   - When `effective_keepalive_interval(keepalive_interval)` is `Some(period)`, create a `tokio::time::Interval` with `MissedTickBehavior::Delay` and call `.reset()` so the first ping fires after one full period (avoids banned `Instant::now()` per `clippy.toml`).
   - On each tick, send `Message::Text(build_keepalive_message().into())` via `futures_util::SinkExt::send`.
   - On send failure, return `Ok(Some(SocketOutcome::PeerDisconnected(err.to_string())))` so the existing auto-reconnect loop handles recovery without aborting the session.
   - Do **not** persist outgoing keep-alive frames to `.jsonl` and do **not** emit TUI log spam.
4. Maintain invariants: max 1 level of `if`/`match` nesting, zero `continue`/`break`, `missing_docs` clean, and `LF` line endings.

## 4. `vd-cli` Changes

Files: `crates/vd-cli/src/config.rs`, `crates/vd-cli/src/cli.rs`, `crates/vd-cli/src/commands.rs`, `crates/vd-cli/src/session.rs`, `crates/vd-cli/src/init_commands.rs`

1. `VelocidroneSection` (`crates/vd-cli/src/config.rs`):
   - Add `pub keepalive_ms: u64` with default `5000` (`DEFAULT_KEEPALIVE_MS`).
   - Add pure helper `pub fn resolve_keepalive_interval(keepalive_ms: u64) -> Option<Duration>` (`0` → `None`, non-zero → `Some(Duration::from_millis(keepalive_ms))`).
2. CLI flags (`crates/vd-cli/src/cli.rs`):
   - Add `--keepalive-ms` to `RunArgs` (`Option<u64>`), `ResumeArgs` (`Option<u64>`), and `CaptureArgs` (`u64`, default `5000`).
3. Config/session threading (`config.rs`, `commands.rs`, `session.rs`):
   - Add `pub keepalive_interval: Option<Duration>` to `ResolvedRunOptions` and `ResolvedResumeOptions`.
   - Thread `keepalive_interval` into `run_capture`, `LiveTaskContext`, and `spawn_live_capture`.
4. Starter config template (`crates/vd-cli/src/init_commands.rs`):
   - Add `keepalive_ms = 5000` under `[velocidrone]` in the starter `vd-cli.toml` template.

## 5. Non-Goals / Out of Scope

- Changing `retry_interval` defaults or adding exponential backoff.
- Adding inbound/outbound remote race-control commands (`startrace`, `abortrace`, `lock`, `activate`).
- Changing `vd-core` state reduction logic (unless live verification reveals an unexpected reply shape that must be handled beyond `VelocidroneEvent::Unknown`).
- Modifying `web/` frontend code or `scripts/sim_server.py`.

## 6. Acceptance Criteria

- [ ] `vd-protocol` sends `{"command":"ping"}` text frames at `keepalive_interval` while connected, does not record outgoing pings to `.jsonl`, skips sending when `None` or `Duration::ZERO`, and transitions cleanly to `Disconnected` + reconnect on send error.
- [ ] `vd-cli` defaults `keepalive_ms = 5000`, supports TOML and `--keepalive-ms` overrides across `run`, `resume`, and `capture` (with `0` disabling keep-alives), and includes `keepalive_ms = 5000` in `vd-cli init`.
- [ ] Integration tests in `crates/vd-protocol/tests/capture_integration_tests.rs`, `crates/vd-cli/tests/cli_config_tests.rs`, and `crates/vd-cli/tests/session_integration_tests.rs` pass.
- [ ] Full Rust quality gates pass: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`.
- [ ] **Live Velocidrone Verification Gate (pre-race):** A 95+ second connection against live `ws://192.168.1.131:60003/velocidrone` stays connected past the 80s mark with zero disconnects, confirms any reply frames are safely ignored by `vd-core`, and confirms zero in-game stutters or Unity log errors.
- [ ] `docs/velocidrone-protocol-samples.md` is updated with the verified keep-alive behavior.
- [ ] All created and modified files use strictly `LF` (`\n`) line endings.
