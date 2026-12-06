# Rust Code Style Guide

Read [general.md](./general.md) first. All Rust code in `crates/*` applies those functional, data-oriented principles in **idiomatic Rust (2024 Edition)**.

---

## 1. Idiomatic Functional & Data-Oriented Rust

1. **Value Transformations Over In-Place Mutation:**
   - Prefer functions that take borrowed/value inputs (`&EventState`, `UnixMicros`, `&[Lap]`) and return fresh typed outputs (`TransitionOutput`, `Vec<SeededFinal>`).
   - Express collection work via clear iterator combinators (`.iter()`, `.filter()`, `.map()`, `.find()`, `.fold()`, `.try_fold()`, `.collect()`). Split multi-step pipelines into small named `pub` pure functions before chains become dense.
   - Prefer immutable `let` bindings and value shadowing (`let finalists = sort_by_seed(finalists);`) over `let mut`.
2. **No `continue`, No `break`, Flat Branching:**
   - Never use `continue` or `break`.
   - Keep `if` / `match` depth to **1 level** (rarely 2; never 3+). Use early `?` / `return` guard clauses and extract match-arm bodies into named functions.
   - In async event loops (`tokio`), avoid giant `loop { select! { ... break / continue } }` blocks. Extract one iteration or connection lifecycle into a focused async function returning an explicit outcome enum (e.g., `ConnectionOutcome::Disconnected(reason)` vs. `ConnectionOutcome::ShutdownRequested`), and drive reconnects via a clean `while` predicate or tail state transition.
3. **Engine / Reducer Pattern (`vd-core` & Protocol Logic):**
   - Keep `vd-core` 100% pure (zero `tokio`, `std::fs`, `std::net`, `std::env`, or wall-clock calls).
   - Even inside I/O crates (`vd-protocol`, `vd-sinks`, `vd-cli`), extract all decision, formatting, validation, rate-window, and JSON shape logic into **pure `pub` synchronous functions** so only thin outer shell functions touch async sockets or files.

---

## 2. Typed Time & the `Clock` Trait

1. **Never Pass Raw `u64` for Time:**
   - Use strongly typed value wrappers (`UnixMicros`, `ElapsedMicros` in `vd_types::time`, plus `std::time::Duration` for intervals). Use `#[serde(transparent)]` where JSON wire formats store integer microseconds so strong Rust types have zero serialization overhead.
2. **Wall Clock Confined Strictly to `SystemClock`:**
   - Direct calls to `SystemTime::now()`, `Instant::now()`, `tokio::time::Instant::now()`, and `chrono::Utc::now()` are **globally banned by Clippy** (`clippy.toml` `disallowed-methods`).
   - Only `vd_types::time::SystemClock` may opt out via `#[expect(clippy::disallowed_methods, reason = "SystemClock is the sole wall-clock adapter")]`.
   - Components that sample current time accept `&impl Clock` (or `Arc<dyn Clock>`); pure functions accept `UnixMicros` / `ElapsedMicros` parameters directly.

---

## 3. Error Handling & Workspace Lints

1. **Panic-Free Production Code:**
   - Workspace lints (`Cargo.toml` + `clippy.toml`) deny `unsafe_code`, `unwrap_used`, `expect_used`, `panic`, `indexing_slicing`, `todo`, `unimplemented`, `dbg_macro`, `cognitive_complexity`, `too_many_lines`, and `missing_docs`.
   - Never slice strings by byte index (`&s[..120]`); truncate UTF-8 strings safely via `.chars()`.
2. **Typed Library Errors vs. Binary Error Reporting:**
   - Library crates (`vd-types`, `vd-protocol`, `vd-core`, `vd-sinks`) return typed `thiserror::Error` enums.
   - Only `vd-cli` and test targets may use `anyhow::Result`.
3. **Rust 2024 `#[expect(...)]` Over `#[allow(...)]`:**
   - Never blanket-silence lints with `#[allow(...)]` in production code. In the rare case a lint override is architecturally required (such as `SystemClock`), use Rust's `#[expect(lint_name, reason = "why")]` so the compiler warns if the exemption becomes stale.

---

## 4. Module Layout & Separate Test Files (Rust 2024 Edition)

1. **Modern Non-`mod.rs` Module Layout:**
   - Never create legacy `foo/mod.rs` files (enforced by `clippy::mod_module_files = "deny"`). Always use `src/foo.rs` alongside `src/foo/child.rs` when splitting submodules.
2. **Binary Crate Structure (`vd-cli`):**
   - Keep `crates/vd-cli/src/main.rs` as a minimal ~10-line entrypoint delegating to `pub` modules exposed from `crates/vd-cli/src/lib.rs`, so CLI parsing, formatting, and orchestration remain externally testable.
3. **All Tests Live in `crates/<crate>/tests/` — Zero Inline `#[cfg(test)]` in `src/`:**
   - **Never** place `#[cfg(test)] mod tests` blocks inside `src/*.rs` (or `src/**/tests.rs`).
   - Place all unit and integration tests in dedicated files under `crates/<crate>/tests/` (using modern submodule layout such as `tests/unit.rs` + `tests/unit/envelope.rs` or focused `tests/*_tests.rs` files).
   - Because Cargo compiles `tests/` as external consumers of the crate, tests naturally verify `pub` pure functions and observable behavior rather than private internals.
   - `clippy.toml` enables `allow-unwrap-in-tests`, `allow-expect-in-tests`, and `allow-panic-in-tests` so test assertions stay ergonomic.

---

## 5. Public API Docs (`///`) & Fakes

1. **IDE-Focused `///` Doc Comments (Enforced by `missing_docs = "deny"`):**
   - Every `pub` module, type, variant, field (on public data structs), trait, and function requires a concise `///` comment written for IDE autocomplete clarity.
2. **Fakes Over Mocks:**
   - Never add `mockall` or mocking macros. Use `FakeClock`, `std::io::Cursor` / `Vec<u8>`, `tempfile::tempdir()`, `#[tokio::test(start_paused = true)]`, and real in-process `127.0.0.1:0` loopback sockets.
