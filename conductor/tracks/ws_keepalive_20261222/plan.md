# Execution Plan: Velocidrone WebSocket Keep-Alive

Track: `ws_keepalive_20261222`

## Phase 1: `vd-protocol` Keep-Alive
- [x] Export `DEFAULT_KEEPALIVE_INTERVAL`, `VELOCIDRONE_PING_COMMAND`, `effective_keepalive_interval`, and `build_keepalive_message` in `crates/vd-protocol/src/capture.rs` and `crates/vd-protocol/src/lib.rs`.
- [x] Add `keepalive_interval: Option<Duration>` to `CaptureConfig` and send periodic `Message::Text(build_keepalive_message().into())` frames in `drive_active_socket` / `step_active_socket` using `tokio::time::Interval` (`MissedTickBehavior::Delay` + `.reset()`), returning `SocketOutcome::PeerDisconnected` on send error without persisting pings to `.jsonl`.
- [x] Add unit and loopback integration tests in `crates/vd-protocol/tests/capture_integration_tests.rs` covering periodic ping delivery, no `.jsonl` recording of outgoing pings, disabled mode (`None` and `Duration::ZERO`), and clean disconnect + reconnect on send failure.

## Phase 2: `vd-cli` Config & Wiring
- [x] Add `keepalive_ms: u64` (default `5000`) to `VelocidroneSection` and pure helper `resolve_keepalive_interval(keepalive_ms: u64) -> Option<Duration>` in `crates/vd-cli/src/config.rs`.
- [x] Add `--keepalive-ms` flag to `RunArgs`, `ResumeArgs`, and `CaptureArgs` in `crates/vd-cli/src/cli.rs`.
- [x] Thread `keepalive_interval: Option<Duration>` through `ResolvedRunOptions`, `ResolvedResumeOptions`, `run_capture` (`crates/vd-cli/src/commands.rs`), `LiveTaskContext`, and `spawn_live_capture` (`crates/vd-cli/src/session.rs`).
- [x] Include `keepalive_ms = 5000` in the starter `vd-cli.toml` template in `crates/vd-cli/src/init_commands.rs`.
- [x] Add tests in `crates/vd-cli/tests/cli_config_tests.rs` and `crates/vd-cli/tests/session_integration_tests.rs` covering defaults, TOML/CLI overrides, `0` disabling keep-alives, and live session keep-alive delivery.

## Phase 3: Docs, Quality Gates & Live Velocidrone Verification
- [x] Update `docs/velocidrone-protocol-samples.md` with the verified keep-alive behavior and any observed reply payload.
- [x] Run Rust quality gates and LF line-ending check:
  - Verify strictly `LF` (`\n`) line endings across all touched files.
  - `cargo fmt --all -- --check`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo test --workspace`
- [x] Verify live against `ws://192.168.1.131:60003/velocidrone` for 95+ seconds: confirm zero disconnects past 80s, inspect any reply frames to ensure `vd-core` ignores them cleanly, and confirm zero in-game stutters/log errors.
