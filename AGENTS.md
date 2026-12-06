# Agent Instructions (Conductor Workflow)

This repository follows the **Conductor** specification-driven workflow under `conductor/`.

## For Orchestrators
- Start by reading `conductor/tracks.md` and `conductor/workflow.md` (and `conductor/index.md` for architecture context).
- Treat completed `[x]` tracks under `conductor/tracks/` and `docs/` as **archived history**—only read them when needed to deduce a contract or protocol detail.
- **Human Approval Gate:** Draft `spec.md` and `plan.md` for any new track and wait for explicit human approval before starting implementation. Pre-approved tracks may run in parallel when instructed.

## For Implementation Subagents
- Keep context minimal: do **not** read completed tracks, `docs/`, or unrelated crates unless your prompt explicitly points to them.
- Read only your assigned track's `spec.md` and `plan.md`, `conductor/code_styleguides/general.md`, and your target language guide (`rust.md` or `typescript-vue.md`).
- Stay strictly within the files and crates assigned in your track's `plan.md`.

## Non-Negotiable Invariants
- Pure functional core / thin I/O shell; max 1 level of `if`/`match` nesting; zero `continue` or `break`.
- Confine wall-clock reads to `SystemClock` (`vd_types::time::Clock` in Rust; `src/clock.ts` in `web/`).
- Separate `tests/` files only (no inline `#[cfg(test)]` or `mod.rs`); strictly `LF` (`\n`) line endings; pass format, lint, and test gates before finishing.

## Workspace Maintenance
- **Slow Rust builds/tests:** Accumulated incremental/build artifacts in `target/` slow `cargo` down over time; if builds or tests get sluggish, run `cargo clean` (or remove stale target artifacts) as a first suspect.
