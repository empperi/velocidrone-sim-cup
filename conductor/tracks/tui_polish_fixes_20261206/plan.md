# Implementation Plan — Track 7: Live Session Reliability, TUI Fixes & RTDB Readiness

- **Track ID:** `tui_polish_fixes_20261206`
- **Specification:** [spec.md](./spec.md)
- **Target Crates/Dirs:** `crates/vd-protocol/`, `crates/vd-core/`, `crates/vd-sinks/`, `crates/vd-cli/`, `web/`

## Phase 1: Engine Protection, TUI Containment & Local Session Reliability

- [ ] **Task 1.1: Diagnose & fix arrow keys triggering Quit (`crates/vd-cli`)**
  - [ ] Add diagnostic logging of raw `crossterm::event::KeyEvent` (code, modifiers, kind) into `SessionSnapshot.recent_logs` (or debug log) to observe what Windows `crossterm` emits before making any key-handling changes.
  - [ ] Fix arrow-key handling once confirmed and add regression tests for `Up`/`Down`/`Left`/`Right` in `crates/vd-cli/tests/tui_tests.rs`.
- [ ] **Task 1.2: Redirect tracing away from stdout in TUI mode (`crates/vd-cli`)**
  - [ ] Route `tracing_subscriber` output in `crates/vd-cli/src/commands.rs` to a log file (if configured) or `std::io::sink()` while TUI mode is active so `warn` logs (command rejections, sink/Firebase warnings) never bleed over the alternate screen.
  - [ ] Keep bounded `recent_logs` / `DirectorAlert` / `status_banner` as the in-TUI channel, apply `Paragraph::wrap(Wrap { trim: true })` to alert/error panels, and verify via `TestBackend` tests.
- [ ] **Task 1.3: Protect uncommitted heats on `Start` & fix `[Space]` feedback (`crates/vd-core`, `crates/vd-cli`)**
  - [ ] Enforce the invariant that `vd-core` never discards heat data without an explicit `DirectorCommand` or a `DirectorAlert`: auto-fold `ReadyToCommit` TT heats on next `Start` (or protect until folded/discarded) and retain uncommitted Finals heats with a `DirectorAlert` (`UncommittedHeatPending`) instead of clearing in `HeatTracker::on_race_start`.
  - [ ] Add `status_banner` feedback in `crates/vd-cli/src/tui/state.rs` when `[Space]` cannot act, verify 1-pilot `CommitHeat` -> `CloseTimeTrials` -> `BracketPreview` (`A-Final` size 1), and add a regression test replaying `multiplayer_race_manager_2finishes_1abort.jsonl` with `auto_commit_time_trials = false`.
- [ ] **Task 1.4: Support non-host Finals & alert on implicit Finals reset (`crates/vd-core`, `crates/vd-cli`)**
  - [ ] Allow `[F]` (`ForceCommitHeat`) on `Running` heats with pilots in `crates/vd-cli/src/tui/state.rs`.
  - [ ] Protect pending Finals heats / raise a `DirectorAlert` on `handle_implicit_heat_reset` instead of silent discard, and display a subtle non-host indicator in the TUI when no `racestatus` frames have been seen.
- [ ] **Task 1.5: Keep live session running on sink I/O errors & unique checkpoint temp files (`crates/vd-cli`, `crates/vd-sinks`)**
  - [ ] Catch `SessionOutputs::dispatch_output` errors in `crates/vd-cli/src/session.rs`, record them in `recent_logs`, emit a `DirectorAlert`, and avoid exiting `drive_live_loop`.
  - [ ] Make `sibling_temp_path` in `crates/vd-sinks/src/checkpoint.rs` unique per process/write (e.g., `<path>.<pid>.<seq>.tmp` with cleanup on failure).
  - [ ] Add unit/integration test verifying a failing sink logs + alerts without terminating the session.
- [ ] **Task 1.6: Resync lagging Local WS clients (`crates/vd-sinks`)**
  - [ ] Update `crates/vd-sinks/src/local_ws.rs` so `broadcast::error::RecvError::Lagged(_)` resends the full `hub.snapshot()`.
  - [ ] Add regression test in `crates/vd-sinks/tests/local_ws_tests.rs`.
- [ ] **Task 1.7: Use deterministic record timestamps in `run_replay_session` (`crates/vd-cli`)**
  - [ ] Seed replay `session_started_at` from the first record's `ts_unix_us` and drive replay command timestamps from the latest replayed record timestamp.
  - [ ] Add regression test verifying non-zero deterministic TT `achieved_at` tie-break offsets during replay.
- [ ] **Task 1.8: Per-pilot defensive `racedata` parsing (`crates/vd-protocol`)**
  - [ ] Update `parse_race_data_value` in `crates/vd-protocol/src/parser.rs` to retain valid pilots even when another pilot entry has an unexpected field type (falling back to `Unknown` only when no valid pilots can be parsed from a non-empty map or the top-level object is invalid).
  - [ ] Add regression test in `crates/vd-protocol/tests/`.
- [ ] **Task 1.9: Add `updatedAt` monotonicity guard in `useLiveRaceFeed.ts` (`web/`)**
  - [ ] Ignore incoming `meta`, `bracket`, or `activeHeat` updates older than the currently displayed `updatedAt`, while still allowing explicit `activeHeat = null` clears.
  - [ ] Add unit test in `web/tests/`.
- [ ] **Task 1.10: Fix Cup chronology sorting, `uid` identity unification & `schemaVersion` guard (`web/`)**
  - [ ] Sort Cup races by `result.completedAt` ascending (with deterministic `raceSlug` tie-break) and use code-point comparison instead of `localeCompare` in `web/src/cup-aggregator/aggregate.ts`.
  - [ ] Unify `null`-`uid` entries with known `uid` by normalized pilot name across races before grouping in `aggregate.ts`.
  - [ ] Enforce `schemaVersion === 1` in `parseEventResult` (`web/src/adapters/parsers.ts`) and add regression tests in `web/tests/`.
- [ ] **Phase 1 Verification Checkpoint (Rust & Web)**
  - [ ] `cargo fmt --all -- --check`
  - [ ] `cargo clippy --workspace --all-targets -- -D warnings`
  - [ ] `cargo test --workspace`
  - [ ] `cargo build --release -p vd-cli`
  - [ ] `npm run lint`, `npm run typecheck`, `npm test` in `web/`

## Phase 2: Firebase RTDB Wire-Format Readiness

- [ ] **Task 2.1: Fix RTDB clear requests in `vd-sinks` (`crates/vd-sinks`)**
  - [ ] Update `crates/vd-sinks/src/firebase.rs` so clearing `None` subtrees (e.g. `ActiveHeat(None)`) issues HTTP `DELETE` (or `PUT` with `null`) instead of `PATCH` with JSON `null`.
  - [ ] Update `crates/vd-sinks/tests/firebase_tests.rs` to assert the valid RTDB clear method.
- [ ] **Task 2.2: Add RTDB missing-key / object-array normalization in `web/` (`web/src/adapters/`)**
  - [ ] Add an RTDB normalization step in `web/src/adapters/firebaseRtdbAdapter.ts` before `parsers.ts` to fill missing arrays as `[]`, missing nullable fields as `null`, and numeric-keyed objects as arrays.
  - [ ] Add RTDB-shaped test fixtures (SSE `put` / stripped-null snapshots) in `web/src/adapters/`.
- [ ] **Task 2.3: Re-queue & retry failed Firebase `meta` / `bracket` patches (`crates/vd-sinks`)**
  - [ ] When `send_patch_best_effort` fails for `Meta` or `Bracket` in `crates/vd-sinks/src/firebase.rs`, re-queue the failed update into `state.pending` (unless superseded by a newer update) and retry with bounded backoff.
  - [ ] Add unit test in `crates/vd-sinks/tests/firebase_tests.rs`.
- [ ] **Phase 2 Verification Checkpoint (Rust & Web)**
  - [ ] `cargo fmt --all -- --check`
  - [ ] `cargo clippy --workspace --all-targets -- -D warnings`
  - [ ] `cargo test --workspace`
  - [ ] `npm run lint`, `npm run typecheck`, `npm test`, `npm run build` in `web/`
