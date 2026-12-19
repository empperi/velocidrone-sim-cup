# Execution Plan: GitHub Binary Releases for `vd-cli` (Windows, Linux, macOS)

Track: `vd_cli_github_releases_20261219`

## Phase 1: Overlay CSS Isolation
- [x] Create `web/src/overlay/overlay.css` containing the extracted `.overlay-*`, `html.overlay-mode` / `body.overlay-mode`, and overlay `prefers-reduced-motion` rules from `web/src/style.css` (lines `1249–1250`, `1258–1259`, `1264–1821`).
- [x] Remove those extracted overlay rules from `web/src/style.css` while preserving all non-overlay desktop/mobile rules and `prefers-reduced-motion` entries.
- [x] Import `./overlay/overlay.css` immediately after `./style.css` in `web/src/main.ts` to keep identical cascade order.
- [x] Verify:
  - `npm --prefix web run lint`
  - `npm --prefix web run typecheck`
  - `npm --prefix web test -- --run`
  - `VITE_DISABLE_STATIC_CUP_DATA=true npm --prefix web run build`

## Phase 2: Build Freshness, Version Stamping & Release Profile
- [x] Add `crates/vd-sinks/build.rs`:
  - Emit `cargo:rerun-if-env-changed=VD_REQUIRE_EMBEDDED_WEB` and `cargo:rerun-if-changed=../../web/dist`.
  - Recursively emit sorted `cargo:rerun-if-changed=<path>` directives for all entries under `../../web/dist` when present.
  - When `VD_REQUIRE_EMBEDDED_WEB=1` and `../../web/dist/index.html` is absent, emit a clear error to stderr and exit non-zero.
  - Follow all workspace lints (`unwrap_used`/`expect_used`/`panic`/`missing_docs`/`too_many_lines` denied, max 1 nesting level, zero `continue`/`break`).
- [x] Update `crates/vd-cli/src/cli.rs`:
  - Add `pub const CLI_VERSION: &str` using `option_env!("VD_CLI_BUILD_VERSION")` with fallback to `env!("CARGO_PKG_VERSION")`.
  - Wire `version = CLI_VERSION` into `#[command(...)]`.
- [x] Add version stamping test in `crates/vd-cli/tests/cli_tests.rs`.
- [x] Add `[profile.release]` (`lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`) to root `Cargo.toml`.
- [x] Verify:
  - `cargo fmt --all -- --check`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo test --workspace`
  - Confirm `VD_REQUIRE_EMBEDDED_WEB=1` fails loudly if `web/dist/index.html` is temporarily absent (or via targeted temp test/check) and succeeds when `web/dist/index.html` exists.

## Phase 3: GitHub Actions Release Workflow
- [x] Create `.github/workflows/release-vd-cli.yml` with 3 jobs using Node-24-native actions (`checkout@v7`, `setup-node@v7`, `upload-artifact@v7`, `download-artifact@v7`, `dtolnay/rust-toolchain@stable`, `Swatinem/rust-cache@v2`):
  1. `build-web`: install `web/` deps, run production build (`VITE_DISABLE_STATIC_CUP_DATA=true`), verify `2026-demo` is absent from `web/dist/assets`, and upload `web-dist` artifact.
  2. `build-binaries`: 4-target matrix (`windows-latest` / `x86_64-pc-windows-msvc`, `ubuntu-latest` / `x86_64-unknown-linux-gnu`, `macos-latest` / `aarch64-apple-darwin`, `macos-latest` / `x86_64-apple-darwin`).
     - Download `web-dist` into `web/dist`.
     - Compute `VD_CLI_BUILD_VERSION` (`<pkg-version>+<short-sha>` on `main`/`workflow_dispatch`, `${GITHUB_REF_NAME#v}` on `v*` tags).
     - Build with `VD_REQUIRE_EMBEDDED_WEB=1 cargo build --release --locked -p vd-cli --target <target>`.
     - Package archive (`vd-cli-windows-x86_64.zip`, `vd-cli-linux-x86_64.tar.gz`, `vd-cli-macos-arm64.tar.gz`, `vd-cli-macos-x86_64.tar.gz`).
     - Run isolated temp-directory standalone smoke test on all 3 native targets (`--version`, `--help`, headless `run`, `/health`, `/overlay` containing `<div id="app">`, referenced `/assets/*.js` and `/assets/*.css`, clean shutdown) and Mach-O `x86_64` + embedded marker check on cross-compiled macOS `x86_64`.
     - Upload each archive artifact.
  3. `publish-release` (`permissions: contents: write`):
     - Download all 4 archives, generate `SHA256SUMS.txt`.
     - On `main` / `workflow_dispatch`: create or update rolling prerelease `vd-cli-latest` (moving tag to current SHA, refreshing release notes with SHA/date/checksums/install guide, uploading with `--clobber`).
     - On `v*` tags: create immutable official release (`--latest`) with auto-generated notes + checksums + install guide and all 5 assets.
- [x] Validate exact path filter list includes all CLI and overlay dependencies and excludes `web/src/style.css`, website-only views/components, `docs/**`, `conductor/**`, `scripts/**`, `data/**`, `firebase.json`, and `database.rules.json`.
- [x] Validate `.github/workflows/release-vd-cli.yml` syntax (PowerShell AST, heredocs, `tomllib`, and `gh` flag checks; note PyYAML/`actionlint` not installed locally).

## Phase 4: Generic Install Documentation & Final Verification
- [x] Update `docs/deployment.md` with a generic **"Installing `vd-cli` (Prebuilt Binaries)"** section covering Windows, Linux, macOS (SmartScreen & Gatekeeper `xattr` notes), `SHA256SUMS.txt` verification, and quick standalone smoke check.
- [x] Confirm zero organization-specific references in workflows, code, or `docs/deployment.md`.
- [x] Run full quality gates:
  - LF (`\n`) line-ending check across all modified/created files.
  - `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`.
  - `npm --prefix web run lint`, `typecheck`, `test -- --run`, and prod build.
- [x] Mark track `[x]` / `completed` once implementation and live workflow verification succeed.
- [x] Post-push live verification (Windows standalone `--version`, `run`, and embedded `/overlay` confirmed working):
  - Watch `CI`, `Deploy Firebase Production`, and `Release vd-cli` via `gh run watch`.
  - Inspect published `vd-cli-latest` GitHub Release assets via `gh release view vd-cli-latest`.
