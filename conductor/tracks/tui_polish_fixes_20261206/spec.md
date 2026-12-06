# Specification — Track 7: Live Session Reliability, TUI Fixes & RTDB Readiness

## Phase 1 — Core Engine, TUI & Local Session Fixes (Field Test + Code Review)

1. **Arrow Keys Triggering Quit Modal (Field Test #1 — Diagnostic-First):**
   - Pressing keyboard arrow keys while the TUI was open triggered the Quit confirmation dialog (`PendingAction::Quit`), even though `crates/vd-cli/src/tui/state.rs` currently ignores arrow keys (`_ => (ui, TuiAction::None)`). Do **not** invent speculative key remaps.
   - Add diagnostic logging of raw `crossterm::event::KeyEvent` (code, modifiers, kind) into `SessionSnapshot.recent_logs` (or debug log) to capture what Windows `crossterm` actually emits on the user's terminal, fix once confirmed, and add regression tests for `KeyCode::Up` / `Down` / `Left` / `Right` in `crates/vd-cli/tests/tui_tests.rs`.

2. **Tracing Output Bleeding Over the TUI Alternate Screen (Field Test #2 / Review HIGH 4):**
   - Root cause: `crates/vd-cli/src/commands.rs:38-39` installs `tracing_subscriber::fmt()` writing to stdout regardless of TUI mode, so `tracing::warn!` (rejected commands in `session.rs:405`, Firebase warnings in `session.rs:228` and `firebase.rs:439`) paints over the `ratatui` alternate screen and wraps across the edge.
   - Fix: when TUI mode is active, route `tracing_subscriber` to a log file (if configured) or `std::io::sink()`, keeping bounded `SessionSnapshot.recent_logs` / `DirectorAlert` / `TuiUiState.status_banner` as the sole in-TUI feedback channel. Also apply `Paragraph::wrap(Wrap { trim: true })` in alert/error panels as secondary polish.

3. **Uncommitted Heat Silently Wiped on Next `racestatus: start` & Silent `[Space]` No-Op (Field Test #3 / Review HIGH 1):**
   - Design invariant: **the engine must never discard heat data without either an explicit `DirectorCommand` or a `DirectorAlert`.**
   - Root cause: `HeatTracker::on_race_start` (`crates/vd-core/src/heat_tracker.rs:186-190`) clears `pilots` unconditionally; `engine.rs:296-301` invokes it on `Start` even when `lifecycle == ReadyToCommit`; `auto_commit_time_trials` is `false` in interactive TUI mode (`session.rs:472,532`); and `[Space]` in `crates/vd-cli/src/tui/state.rs:303-316` is a silent no-op when `lifecycle != ReadyToCommit`.
   - Fix:
     - In `TimeTrials`: fold a `ReadyToCommit` heat automatically on the next `Start` (leaving the post-finish window open to `[D]` discard before the next race starts), or keep explicit commit + protect `ReadyToCommit`.
     - In `FinalsRunning`: on `Start` while `ReadyToCommit`, do **not** clear; retain the uncommitted heat as pending and emit a `DirectorAlert` (e.g., `UncommittedHeatPending`) until committed or discarded.
     - In TUI: show a clear `status_banner` message when `[Space]` cannot act.
     - Verify 1-pilot `CommitHeat` -> `CloseTimeTrials` -> `BracketPreview` (`A-Final` size 1) and add a regression test replaying `testdata/captures/multiplayer_race_manager_2finishes_1abort.jsonl` with `auto_commit_time_trials = false`.

4. **Non-Host Streams (No `racestatus`) Cannot Run Finals (Review HIGH 2):**
   - `testdata/captures/multiplayer_non_host_3pilots.jsonl` contains zero `racestatus` frames, so `lifecycle` stays `Running`. Currently `[F]` (`ForceCommitHeat`) is gated on `ReadyToCommit` in `crates/vd-cli/src/tui/state.rs:319-320` (even though `engine.rs:239` allows `Running`), `[C]` (`CutHeatShort`) enforces strict roster matching (`force_roster = false`), and `handle_implicit_heat_reset` (`engine.rs:364-372`) silently discards Finals heats.
   - Fix: allow `[F]` on `Running` heats with pilots in the TUI, protect pending Finals heats / raise a `DirectorAlert` on implicit Finals reset instead of silent discard, and display a subtle non-host indicator in the TUI when no `racestatus` frames have been seen.

5. **Sink I/O Errors Terminate the Live Race Session (Review HIGH 5):**
   - `SessionOutputs::dispatch_output(...).await?` in `crates/vd-cli/src/session.rs:376,401` propagates any checkpoint/export/sink error out of `drive_live_loop`, aborting the event and exiting the TUI (especially risky on Windows with file locks or antivirus interference during atomic `fs::rename`).
   - Fix: catch sink errors in `crates/vd-cli/src/session.rs`, record them in `recent_logs` and surface a `DirectorAlert`, and keep the live race session running.

6. **Lagging Local WebSocket Clients Silently Drop Updates (Review MEDIUM 7):**
   - `crates/vd-sinks/src/local_ws.rs:214` ignores `broadcast::error::RecvError::Lagged(_)`, potentially dropping `Meta` or `Bracket` frames for slow spectators.
   - Fix: on `RecvError::Lagged(_)`, resend the full current `hub.snapshot()` so the client resynchronizes cleanly.

7. **Deterministic Replay Timestamps (Review MEDIUM 8):**
   - `run_replay_session` (`crates/vd-cli/src/session.rs:447,337,841`) seeds `session_started_at` from wall clock (`clock.now()`) while replaying historical `record.ts_unix_us`, saturating `elapsed_since` to `0` and degenerating Time Trial tie-breaks to alphabetical order.
   - Fix: seed replay `session_started_at` from the first record's `ts_unix_us` and drive replay command timestamps from the latest replayed record timestamp.

## Phase 2 — Firebase RTDB Wire-Format Readiness (Review HIGH 3, pre-live-Firebase)

8. **Firebase RTDB Clear Method & Missing-Key Normalization (Review HIGH 3):**
   - **(a)** `crates/vd-sinks/src/firebase.rs:138`: clearing `/live/active_heat` (`FirebaseSinkUpdate::ActiveHeat(None)`) currently sends `PATCH` with JSON `null` (which RTDB REST rejects with HTTP 400). Use HTTP `DELETE` (or `PUT` with `null`) for clearing `None` subtrees, and update `crates/vd-sinks/tests/firebase_tests.rs`.
   - **(b)** `web/src/adapters/firebaseRtdbAdapter.ts`: RTDB omits `null` fields and empty arrays (`[]`), and may return arrays as numeric-keyed objects. Add an RTDB normalization layer before the strict parsers in `web/src/adapters/parsers.ts` (normalizing missing arrays to `[]`, missing nullable fields to `null`, and numeric-keyed objects to arrays), with RTDB-shaped test fixtures in `web/src/adapters/`.

## Explicitly Deferred / Out of Scope for Track 7

- **Review MEDIUM 6 (Firebase 256-slot FIFO channel backpressure -> latest-value `watch` per subtree):** Valid observation, deferred to a future Firebase live-hardening pass once live RTDB testing begins.
- **Review MEDIUM 8 sub-note (`achieved_at` recording best-window moment vs. heat update time):** Minor for 3-lap heats; defer unless tie-break granularity requires it.
- **Review Architecture Note #4 (`docs/design.md` §5.2 SSG vs. SPA wording):** Cup Standings already loads build-time static data with zero DB reads; pre-rendered HTML SSG belongs to the future Firebase Hosting / CI/CD track.
