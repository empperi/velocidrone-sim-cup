# Specification — Track 7: TUI Key Handling, Error Containment & Single-Pilot Time Trial Fix

## Issues Observed in Live Field Test (`2026-12-06`)

1. **Arrow Keys Triggering Quit Modal:**
   - Pressing keyboard arrow keys while the TUI is open opened the Quit confirmation dialog (`PendingAction::Quit`).
   - Fix `crates/vd-cli/src/tui/state.rs` (and/or key event parsing) so `KeyCode::Up` / `Down` / `Left` / `Right` are never misclassified as `'q'`/`Quit`, and add regression tests in `crates/vd-cli/tests/tui_tests.rs`.
2. **Command Error Bleeding Over the Alternate Screen:**
   - Triggering a command error (e.g. `CloseTimeTrials` failing with `"cannot proceed with empty roster"`) printed raw text onto the terminal on top of the `ratatui` UI, wrapping awkwardly over the screen edge.
   - Route command errors into `SessionSnapshot.recent_logs` / `TuiUiState.status_banner` (suppressing `tracing_subscriber` stdout/stderr console writes while TUI alternate screen is active), and wrap alert/error text cleanly inside bounded `ratatui` panels (`Paragraph::wrap(Wrap { trim: true })`).
3. **Single-Pilot `CloseTimeTrials` Returning `"cannot proceed with empty roster"`:**
   - After committing 1 solo Time Trial heat with `[Space]`, closing Time Trials reported `"cannot proceed with empty roster"` even though 1 pilot had a recorded time.
   - Inspect `crates/vd-core/src/engine.rs` (`apply_commit_heat` / `apply_close_time_trials`) and `crates/vd-cli/src/session.rs` to verify whether `time_trials` wasn't populated on solo `CommitHeat` or whether `CloseTimeTrials` checked the wrong collection, and add a regression test for 1-pilot Time Trials -> `BracketPreview` (`A-Final` with 1 pilot).
