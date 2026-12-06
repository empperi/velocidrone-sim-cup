# Implementation Plan — Track 7: TUI Key Handling, Error Containment & Single-Pilot Time Trial Fix

- **Track ID:** `tui_polish_fixes_20261206`
- **Specification:** [spec.md](./spec.md)
- **Target Crates:** `crates/vd-core/`, `crates/vd-cli/`

## Phase 1: Root-Cause Fixes & Regression Tests

- [ ] **Task 1.1: Fix arrow keys triggering Quit in `crates/vd-cli/src/tui/state.rs`**
  - [ ] Inspect key matching in `handle_key_event` and Windows `crossterm` event handling; ensure arrow keys do not trigger `PendingAction::Quit`.
  - [ ] Add regression tests in `crates/vd-cli/tests/tui_tests.rs`.
- [ ] **Task 1.2: Contain command errors inside the TUI layout (`crates/vd-cli`)**
  - [ ] Disable console `tracing` output (or route logs only to `SessionSnapshot.recent_logs` / log file) while `TerminalGuard` is active so raw lines never bleed over the alternate screen.
  - [ ] Render `DirectorAlert` / command errors inside bounded wrapped `ratatui` widgets (`Wrap { trim: true }`) and verify via `TestBackend` tests.
- [ ] **Task 1.3: Fix 1-pilot Time Trial `CloseTimeTrials` (`crates/vd-core`)**
  - [ ] Reproduce and fix why 1 committed solo Time Trial pilot produced `"cannot proceed with empty roster"` on `CloseTimeTrials`.
  - [ ] Add regression test in `crates/vd-core/tests/` verifying 1-pilot `CommitHeat` -> `CloseTimeTrials` -> `BracketPreview` (`A-Final` size 1).
- [ ] **Verification Checkpoint**
  - [ ] `cargo fmt --all -- --check`
  - [ ] `cargo clippy --workspace --all-targets -- -D warnings`
  - [ ] `cargo test --workspace`
  - [ ] `cargo build --release -p vd-cli`
