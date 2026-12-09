# Agent Instructions (Conductor Workflow)

This repository follows the **Conductor** specification-driven workflow under `conductor/`.

## For Orchestrators
- Start by reading `conductor/tracks.md`, `conductor/workflow.md`, and `conductor/index.md`.
- Treat completed `[x]` tracks under `conductor/tracks/` and `docs/` as **archived history**—consult only when needed to verify a contract or protocol detail.
- **Human Approval Gate:** Draft `spec.md` and `plan.md` for any new track and wait for explicit human approval before implementation.

## For Implementation Subagents
- Keep context minimal: read `conductor/code_styleguides/general.md`, your target language guide (`rust.md` or `typescript-vue.md`), and ONLY the specific track/code files assigned by the orchestrator.
- Do **not** read non-styleguide files (`README.md`, `docs/`, `conductor/product.md`, `conductor/tech-stack.md`, `conductor/index.md`, completed tracks, or unrelated crates/directories) unless explicitly instructed by the orchestrator.
- Stay strictly within the files and crates assigned to your task.

## Non-Negotiable Invariants
- Pure functional core / thin I/O shell; max 1 level of `if`/`match` nesting; zero `continue` or `break`.
- Confine wall-clock reads to `SystemClock` (`vd_types::time::Clock` in Rust; `src/clock.ts` in `web/`).
- Separate `tests/` files only (no inline `#[cfg(test)]` or `mod.rs`); strictly `LF` (`\n`) line endings; pass format, lint, and test gates before finishing.

## Workspace Maintenance
- **Slow Rust builds/tests:** Accumulated incremental/build artifacts in `target/` slow `cargo` down over time; if builds or tests get sluggish, run `cargo clean` as a first suspect.
