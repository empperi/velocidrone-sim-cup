# Agentic Development Workflow

This document defines the step-by-step execution rules for coding agents implementing Conductor tracks in this repository. These instructions are intentionally strict so implementation models can execute reliably and deterministically, including when multiple tracks run in parallel.

## 1. Track Lifecycle
1. **Human Approval Gate (Before Implementation):**
   - Never create and begin implementing a new track automatically. When drafting a new track, create its `spec.md` and `plan.md` first and **stop for explicit human maintainer approval** before writing any implementation code.
   - Only tracks whose `spec.md` and `plan.md` have already been approved by the human maintainer may be implemented (including executing multiple pre-approved tracks in parallel when explicitly instructed).
2. **Context Loading:** Before writing code, read:
   - Your assigned track's `spec.md` and `plan.md`
   - `conductor/product-guidelines.md` and `conductor/tech-stack.md`
   - Relevant style guide(s) in `conductor/code_styleguides/`
3. **Sequential Task Execution:** Work through `plan.md` **strictly in order**, phase by phase and task by task.
   - Mark the active task `[~]` in `plan.md` (and update `metadata.json` status to `"in_progress"` on the first task).
   - Complete implementation and automated verification for that task before marking it `[x]`.
4. **Strict Scope Boundary:**
   - Do **not** edit files or crates outside the paths specified in your `plan.md`.
   - Do **not** add unrequested features, speculative abstractions, or extra dependencies not approved in `plan.md` / `tech-stack.md`.

## 2. Test-Driven Implementation Loop (TDD)
For every functional task in `plan.md`:
1. **Write or update tests first** covering happy paths and edge cases named in `plan.md`.
2. **Implement the minimal, clean solution** required to make the tests pass.
3. **Run verification gates** before marking `[x]`:
   - For Rust changes:
     - `cargo fmt --all -- --check`
     - `cargo clippy --workspace --all-targets -- -D warnings`
     - `cargo test --workspace`
   - For Web (`web/`) changes (once initialized):
     - `npm run typecheck`
     - `npm test -- --run`
     - `npm run build`
4. **Line Endings:** Always write files with `LF` (`\n`) line endings.

## 3. Handling Blockers & Ambiguity
- Never weaken tests, silence compiler/clippy lints (`#[allow(...)]`), or use `.unwrap()` in library code just to force a green build.
- If a task in `plan.md` conflicts with an existing type contract or fails due to an external environment blocker, stop on that task, leave it marked `[~]`, document the exact error clearly, and ask the human maintainer rather than improvising architectural changes.

## 4. Track Completion
When every task and phase checkpoint in `plan.md` is `[x]` and all verification commands pass with zero warnings:
1. Update the track's `metadata.json` (`"status": "completed"`, fresh `"updated_at"` ISO-8601 timestamp).
2. Mark the track `[x]` in `conductor/tracks.md` (only when executing solo or explicitly instructed in `plan.md`).
