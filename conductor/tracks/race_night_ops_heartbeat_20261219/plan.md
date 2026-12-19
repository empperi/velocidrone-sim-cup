# Execution Plan: Race-Night Operations & Crash-Proof Live Status

Track: `race_night_ops_heartbeat_20261219`

## Phase 1: Cup Cleanup & Starter Config Scaffolding (`vd-sinks`, `vd-cli`)
- [x] Add `delete_cup_race(&self, cup_id: &str, race_slug: &str)` and `delete_cup(&self, cup_id: &str)` to `crates/vd-sinks/src/firebase.rs` with slug validation and single `401` token-refresh retry.
- [x] Add integration tests in `crates/vd-sinks/tests/firebase_tests.rs` (success, `401` refresh retry, invalid slug rejection).
- [x] Add `CupCommand::DeleteRace` and `CupCommand::DeleteCup` to `crates/vd-cli/src/cli.rs` and `crates/vd-cli/src/cup_commands.rs` with pure confirmation helpers (`yes` / `<cupId>`) and `--yes` bypass.
- [x] Add `Commands::Init` to `crates/vd-cli/src/cli.rs`, `crates/vd-cli/src/init_commands.rs`, `crates/vd-cli/src/commands.rs`, and `crates/vd-cli/src/lib.rs` (pure TOML/JSON template builders, overwrite guard unless `--force`, slug validation).
- [x] Add CLI parsing and command unit/integration tests in `crates/vd-cli/tests/`.

## Phase 2: Crash-Proof `/live/meta` Heartbeat (`vd-cli`)
- [x] Add `DEFAULT_LIVE_HEARTBEAT_INTERVAL = Duration::from_secs(60)` and injectable heartbeat interval helper in `crates/vd-cli/src/session.rs`.
- [x] Wire periodic `/live/meta` refresh into `run_live_runner` only when `state.active` is `true` (leaving `standings_and_bracket`, `active_heat`, and checkpoints untouched; leaving `run_replay_session` untouched).
- [x] Add tests confirming heartbeat refreshes `updatedAt` and publishes `/live/meta` without rewriting checkpoints or active heat (plus bounded 500ms `/ws` shutdown drain in `finish_live_tasks`).

## Phase 3: Client-Side Staleness Detection (`web/`)
- [x] Add `DEFAULT_LIVE_STALE_TIMEOUT_MS`, `DEFAULT_STALE_CHECK_INTERVAL_MS`, pure `isMetaStale`, optional `{ clock, staleAfterMs, checkIntervalMs }`, periodic `setInterval` cleanup, and `isStale` ref in `web/src/composables/useLiveRaceFeed.ts` (strictly using `web/src/clock.ts`).
- [x] Update `web/src/views/LiveRaceView.vue` to display the offline heartbeat-timeout notice (no pulsing live dot) when `isStale` is `true`.
- [x] Update `web/src/views/OverlayView.vue` to disable staleness (`Number.POSITIVE_INFINITY`) for `?demo=...` presets while keeping live overlays stale-aware.
- [x] Add `FakeClock`-based unit and view tests in `web/tests/` covering fresh, exact boundary, stale, recovered, and demo modes.

## Phase 4: Documentation & Final Verification
- [x] Update `docs/deployment.md` (100% generic) with `vd-cli init`, `vd-cli cup delete-race`, `vd-cli cup delete-cup`, 60s heartbeat / 3-minute stale timeout, and immutable `v0.1.0` tag checklist.
- [x] Update `docs/fpvfinland-integration.md` with the 60s heartbeat guarantee and `180_000 ms` staleness check snippet for `/live/meta.json`.
- [x] Run full quality gates:
  - LF (`\n`) line-ending check across all touched files.
  - `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`.
  - `npm --prefix web run lint`, `typecheck`, `test -- --run`, and `VITE_DISABLE_STATIC_CUP_DATA=true npm --prefix web run build`.
- [ ] Optional post-release check: tag `v0.1.0` when ready to exercise the immutable `v*` branch of `.github/workflows/release-vd-cli.yml`.
