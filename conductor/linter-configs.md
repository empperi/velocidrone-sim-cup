# Linter & Formatter Configurations

This document tracks the mechanical linter and formatter configurations that enforce the codebase's architectural and functional programming rules automatically.

---

## 1. Active Root Configurations (In Repository Root)

- **[rustfmt.toml](../rustfmt.toml):** Enforces Rust `2024` edition formatting, `Unix` (`LF`) line endings even on Windows machines, and a `100`-character max line width.
- **[clippy.toml](../clippy.toml):**
  - Permits `.unwrap()`, `.expect()`, and `panic!()` inside external `tests/` crates (`allow-*-in-tests = true`) while keeping them strictly banned in all production `src/` targets.
  - Enforces short, low-branching functions (`cognitive-complexity-threshold = 10`, `too-many-lines-threshold = 50`).
  - Globally bans direct wall-clock calls (`SystemTime::now`, `Instant::now`, `tokio::time::Instant::now`, `chrono::Utc::now`, `chrono::Local::now`) via `disallowed-methods`, confining OS clock access strictly to `vd_types::time::SystemClock`.
- **[.editorconfig](../.editorconfig):** Enforces `LF` line endings, UTF-8 encoding, and consistent indentation across JetBrains IDEs, VS Code, and CLI editors.

---

## 2. Required Cargo Workspace Lints (`Cargo.toml`)

Root `Cargo.toml` must declare the following `[workspace.lints]` block, inherited via `[lints] workspace = true` in every crate under `crates/*`:

```toml
[workspace.lints.rust]
unsafe_code = "forbid"
missing_docs = "deny"

[workspace.lints.clippy]
all = { level = "deny", priority = -1 }
pedantic = { level = "warn", priority = -1 }
unwrap_used = "deny"
expect_used = "deny"
panic = "deny"
indexing_slicing = "deny"
todo = "deny"
unimplemented = "deny"
dbg_macro = "deny"
cognitive_complexity = "deny"
too_many_lines = "deny"
disallowed_methods = "deny"
mod_module_files = "deny"
needless_continue = "deny"
# Pedantic relaxations to keep idiomatic FP Rust ergonomic without noisy false positives:
module_name_repetitions = "allow"
must_use_candidate = "allow"
missing_errors_doc = "allow"
```

> **Note for `crates/*/tests/*.rs`:** Because `missing_docs = "deny"` and `indexing_slicing = "deny"` apply across `--all-targets` when inherited from `[workspace.lints]`, external test entry files under `crates/*/tests/*.rs` may include `#![allow(missing_docs, clippy::indexing_slicing)]` at the top of the test file while production `src/` files must never use `#[allow(...)]`.

---

## 3. Required Web Linter Configuration (`web/eslint.config.ts`)

When the `web/` workspace is initialized in its Conductor track, configure ESLint (`eslint`, `typescript-eslint`, `eslint-plugin-vue`, `eslint-plugin-jsdoc`) with these mandatory rules:

```ts
// Core architectural & FP rules required in web/eslint.config.ts:
{
  rules: {
    // Max 1 level of conditional nesting
    'max-depth': ['error', 1],
    // Short, single-responsibility functions
    'complexity': ['error', 8],
    'max-lines-per-function': ['error', { max: 45, skipBlankLines: true, skipComments: true }],
    // Ban continue, break, and labels completely
    'no-continue': 'error',
    'no-labels': 'error',
    'no-restricted-syntax': [
      'error',
      {
        selector: 'BreakStatement',
        message: 'break is forbidden; use pure array combinators, early return, or step functions.',
      },
    ],
    // No parameter mutation
    'no-param-reassign': ['error', { props: true }],
    // Confine wall-clock reads strictly to SystemClock in src/clock.ts
    'no-restricted-properties': [
      'error',
      {
        object: 'Date',
        property: 'now',
        message: 'Read current time via the injected Clock interface (SystemClock / FakeClock).',
      },
      {
        object: 'performance',
        property: 'now',
        message: 'Read current time via the injected Clock interface (SystemClock / FakeClock).',
      },
    ],
    // Strict TypeScript & zero `any`
    '@typescript-eslint/no-explicit-any': 'error',
    '@typescript-eslint/explicit-function-return-type': ['error', { allowExpressions: true }],
  },
}
```
*(With a single file-scoped override on `web/src/clock.ts` allowing `Date.now` inside `SystemClock`, and test-file overrides on `web/tests/**/*.test.ts` relaxing `max-lines-per-function` for `describe(...)` blocks.)*
