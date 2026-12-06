# General Code Style & Design Guide

These principles govern **all** code in this repository across both Rust and TypeScript. Every architectural and implementation choice optimizes for **human comprehension, predictability, and trivial behavioral testing**.

---

## 1. Functional Core, Imperative Shell (Data In → Data Out)

1. **Pure Functions by Default:**
   - Default to pure functions: all inputs arrive as explicit parameters, all outputs leave via the return value, and nothing is mutated or performed behind the scenes.
   - Keep mutable local variables to an absolute minimum. Mutable local state is the primary source of subtle bugs and mental overhead when reading code.
2. **Idiomatic FP — Not Academic Gymnastics:**
   - Write idiomatic Rust and TypeScript with a functional mindset—do **not** try to write Haskell or Clojure in Rust/TS.
   - Prefer clear transformations (`iter().filter(...).map(...)`, immutable value returns, pattern matching) over mutable accumulator loops, splitting multi-stage pipelines into small, named helper functions before they become dense.
3. **Separate Decisions from Effects (Engine Pattern):**
   - Never interleave business decisions with I/O (sockets, files, HTTP requests, wall clocks, console output).
   - Pure functions compute **plain data describing the next state and any effects/actions to emit** (e.g., `Transition { next_state, diffs, alerts }`).
   - A thin "imperative shell" / engine sits at the outer boundary: it reads raw input, feeds typed data into pure functions, and executes the returned effect descriptors against sinks (disk, Firebase RTDB, local WS, terminal).

---

## 2. Single Responsibility, Flat Control Flow & Loop Discipline

1. **Short Functions That Do One Thing (SRP):**
   - Each function must have one clear responsibility at a single level of abstraction. If summarizing what a function does requires the word *"and"*, split it.
   - Functions are enforced by linters to stay short (~5–35 lines for logic functions) with minimal cognitive complexity.
2. **Compose Capabilities from Small Building Blocks:**
   - Build workflows (scoring heats, seeding bump-up finals, fingerprinting JSON shapes, handling session steps) by composing small, public pure functions rather than writing private helper mazes or monolithic procedures.
3. **Strict Conditional Nesting Limit (Max 1 Level):**
   - Standard functions should have **at most 1 level** of `if` / `match` / `switch` nesting.
   - Two levels of nesting may be accepted only in *rare* cases where extracting a function demonstrably harms readability.
   - **Three or more levels of conditional nesting is strictly forbidden.** Use guard clauses / early returns (`?`) and extract inner branches into named pure functions.
4. **No `continue` or `break`:**
   - Usage of `continue` and `break` in loops is **forbidden**. The sole exception is a measured, proven performance hot path where no functional alternative suffices (expected count in this project: **zero**).
   - Express iteration via combinators (`filter`, `map`, `find`, `take_while`, `fold`, `try_fold`), stream combinators, or small step functions returning an explicit continuation enum (e.g., `StepOutcome::Continue(next_state)` vs. `StepOutcome::Stop(summary)`).

---

## 3. Domain Modeling & Time Abstraction

1. **Make Illegal States Unrepresentable:**
   - Avoid "boolean flag soup" (`is_loading`, `is_connected`, `has_failed`) or structs full of loosely coupled `Option` fields that are only valid in certain combinations.
   - Model mutually exclusive states with algebraic data types (Rust `enum`s, TypeScript discriminated unions).
2. **Parse, Don't Validate:**
   - Parse untrusted external data (WebSocket frames, CLI args, config JSON) into strongly typed domain values at the system boundary so core functions never re-check raw string/number invariants.
3. **Typed Time + Explicit `Clock` Interface:**
   - **Never** represent points in time or durations with bare primitives (`u64`, `number`) whose types fail to convey temporal meaning or units. Always use dedicated domain time types (`UnixMicros`, `ElapsedMicros`, `Duration` in Rust; branded `UnixMicros`, `DurationMs` in TypeScript).
   - Define an explicit **`Clock` interface** (`trait Clock` / `interface Clock`) returning typed timestamps.
   - **Only** the single production `SystemClock` implementation in the entire codebase is permitted to read the OS wall clock (`SystemTime::now()`, `Date.now()`). Orchestration shells receive an injected `Clock`, pure domain functions receive typed `UnixMicros` / `ElapsedMicros` values as parameters, and tests control time deterministically via `FakeClock`.
4. **Avoid Speculative Abstractions:**
   - Plain data structures + pure functions beat class hierarchies and trait/interface indirection. Introduce a trait or TypeScript interface **only** at genuine boundary seams where production and Fake implementations exist (`Clock`, `RaceFeedAdapter`, output sinks).

---

## 4. Comments & Public API Documentation

1. **Comments Explain *Why*, Never *What*:**
   - Do **not** narrate what code does (`// increment counter`, `// filter active pilots`). If code needs a "what" comment, rename identifiers or extract a well-named function.
   - Write inline comments **only** for non-obvious domain rules, simulator quirks, mathematical invariants, or deliberate trade-offs.
2. **Never Put Change History in Comments:**
   - Never reference past states, tracks, PRs, or refactors (`// Changed from Vec`, `// Added in Track 2`, `// Previously did X`). Comments describe the system as it exists today; `git log` owns history.
3. **Public API Doc Comments Designed for IDE Autocomplete:**
   - Every public module, type, trait/interface, and public function **must** have a concise doc comment (`///` in Rust—enforced via `missing_docs = "deny"`, `/** ... */` in TypeScript).
   - Write doc comments from the perspective of a developer browsing IDE autocomplete:
     - **First sentence:** Crisp summary of purpose and return meaning—just enough to choose the right function from an autocomplete popup without opening its body.
     - Mention non-obvious invariants or failure modes concisely without redundant parameter tables that just echo type signatures.

---

## 5. Testing Philosophy: Separate Files, Fakes Over Mocks, Behavior Over Internals

1. **Tests Live in Dedicated Test Files Targeting Public APIs:**
   - Never embed unit tests inside production source files. Because capabilities are composed from small, pure public functions, private functions should be rare and never tested directly.
   - Place all tests in separate test files exercising public module/crate APIs.
2. **No Mocking Frameworks — Use Fakes and Plain Data:**
   - Do **not** use mocking frameworks (`mockall`, `vi.fn()` / `vi.mock()` internal call spies).
   - Pure logic tests pass plain typed inputs in and assert returned data structs out.
   - Boundary tests use lightweight stateful **Fakes** (`FakeClock`, `FakeRaceFeedAdapter`, in-memory buffers, or real ephemeral `127.0.0.1:0` loopback sockets).
3. **Test Observable Behavior, Not Implementation Details:**
   - Assert **outcomes** (produced states, written `.jsonl` records, rendered standings), never internal call sequences or counts.
