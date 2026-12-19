# Specification: GitHub Binary Releases for `vd-cli` (Windows, Linux, macOS)

## 1. Goal & Motivation

Alongside the existing Firebase Hosting production deployment, the repository needs automated GitHub Releases that build and publish standalone, zero-dependency `vd-cli` binaries—with the OBS `/overlay` web bundle embedded directly inside the executable.

Key requirements:
- Build binaries **only** when `vd-cli`, its Rust dependencies, or the embedded OBS `/overlay` code/assets change (website-only CSS or page changes must **not** trigger binary builds).
- Support **Windows, Linux, and macOS** since the crate graph is pure Rust + `rustls` + `ring` with no external C/OpenSSL/`pkg-config` requirements.
- Prove portability in CI by extracting each native release archive into an isolated temp directory outside the git checkout and smoke-testing both `--version`/`--help` and the embedded `/overlay` HTTP server.
- Keep all workflows, build logic, and documentation completely generic.

## 2. Cross-Platform Feasibility & Release Targets

Dependency audit confirmed `vd-cli` and its transitive workspace crates (`vd-types`, `vd-protocol`, `vd-core`, `vd-sinks`) have zero native C/OpenSSL/`pkg-config` dependencies:
- TLS uses `reqwest` with `default-features = false, features = ["json", "rustls-tls"]` (`rustls` + `ring`).
- Platform-specific code is limited to a single `#[cfg(unix)]` file-permission helper in `crates/vd-sinks/src/firebase_auth.rs`.
- Web assets are embedded at compile time via `rust-embed`.

Release matrix (4 standalone archives + checksums):

| Archive | Rust Target | GitHub Runner | Notes |
| :--- | :--- | :--- | :--- |
| `vd-cli-windows-x86_64.zip` | `x86_64-pc-windows-msvc` | `windows-latest` | Native build + smoke test |
| `vd-cli-linux-x86_64.tar.gz` | `x86_64-unknown-linux-gnu` | `ubuntu-latest` | Native build + smoke test |
| `vd-cli-macos-arm64.tar.gz` | `aarch64-apple-darwin` | `macos-latest` | Native build + smoke test |
| `vd-cli-macos-x86_64.tar.gz` | `x86_64-apple-darwin` | `macos-latest` | Cross-compiled via Xcode universal SDK + `rustup target add x86_64-apple-darwin`; verified via `file` + embedded marker check |
| `SHA256SUMS.txt` | — | `ubuntu-latest` | SHA-256 digests covering all 4 archives |

## 3. Overlay CSS Isolation (`web/src/overlay/overlay.css`)

Right now, OBS `/overlay` styling lives at the bottom of `web/src/style.css` alongside website styling, so editing website CSS would either falsely trigger `vd-cli` rebuilds or miss overlay CSS edits if excluded.

To isolate them cleanly without changing visuals or cascade order:
- Extract all `.overlay-*`, `html.overlay-mode` / `body.overlay-mode`, and overlay `prefers-reduced-motion` rules from `web/src/style.css` (lines `1249–1250`, `1258–1259`, and `1264–1821`) into `web/src/overlay/overlay.css`.
- Import `./overlay/overlay.css` immediately after `./style.css` in `web/src/main.ts`.
- Preserve identical rule ordering, selector specificity, animations, and transparent `1920×1080` overlay behavior.

Outcome:
- Editing website CSS (`web/src/style.css`) triggers **only** Firebase Hosting deploy—never `vd-cli` binary builds.
- Editing OBS overlay CSS (`web/src/overlay/overlay.css`) triggers **both** Firebase Hosting deploy and `vd-cli` binary builds.

## 4. Exact Path Filtering (`.github/workflows/release-vd-cli.yml`)

Triggers:
- `push` to `main` matching **only**:
  - `Cargo.toml`
  - `Cargo.lock`
  - `crates/**`
  - `web/src/overlay/**`
  - `web/src/components/overlay/**`
  - `web/src/views/OverlayView.vue`
  - `web/src/adapters/**`
  - `web/src/composables/**`
  - `web/src/generated/**`
  - `web/src/viewHelpers.ts`
  - `web/src/clock.ts`
  - `web/src/App.vue`
  - `web/src/main.ts`
  - `web/src/router.ts`
  - `web/index.html`
  - `web/package.json`
  - `web/package-lock.json`
  - `web/vite.config.ts`
  - `.github/workflows/release-vd-cli.yml`
- `push` to `v*` semver tags (no path filter).
- `workflow_dispatch` (manual trigger).

Explicitly excluded (must **not** trigger `release-vd-cli.yml` on `main` pushes):
- `web/src/style.css`
- Website-only views (`CupStandingsView.vue`, `RaceDetailView.vue`, `LiveRaceView.vue`)
- Non-overlay components (`ActiveHeatTable.vue`, `FinalRaceSummary.vue`, `FinalsBracketGrid.vue`, `TimeTrialTable.vue`)
- `web/src/cup-aggregator/**`, `web/src/plugins/**`, `web/tests/**`
- `firebase.json`, `database.rules.json`
- `docs/**`, `conductor/**`, `scripts/**`, `data/**`

## 5. Guaranteed Fresh Embedded Overlay (`crates/vd-sinks/build.rs`)

`rust-embed` reads `web/dist` at compile time, which can silently serve stale or empty assets under Cargo caching or incremental builds when only `web/dist` changes.

Add `crates/vd-sinks/build.rs` that:
- Emits `cargo:rerun-if-env-changed=VD_REQUIRE_EMBEDDED_WEB`.
- Emits `cargo:rerun-if-changed=../../web/dist`.
- Recursively walks `../../web/dist` (sorted entries) and emits `cargo:rerun-if-changed=<entry>` for every file/directory so any changed hashed asset forces recompilation of `vd-sinks`.
- When `VD_REQUIRE_EMBEDDED_WEB=1` is set (used in release CI), exits non-zero with a clear stderr message if `../../web/dist/index.html` does not exist.
- When `VD_REQUIRE_EMBEDDED_WEB` is unset (normal local development and `cargo test`), preserves existing `#[allow_missing = true]` fallback behavior.
- Complies with all workspace lints (`unwrap_used = "deny"`, `expect_used = "deny"`, `panic = "deny"`, `missing_docs = "deny"`, `too_many_lines = "deny"`, max 1 level of `if`/`match` nesting, zero `continue`/`break`).

## 6. Build Version Stamping & Lean Release Profile

- **`crates/vd-cli/src/cli.rs`:** Define `pub const CLI_VERSION: &str` using `option_env!("VD_CLI_BUILD_VERSION")` with fallback to `env!("CARGO_PKG_VERSION")`, and pass `version = CLI_VERSION` to `#[command(name = "vd-cli", version = CLI_VERSION, ...)]`.
- **Root `Cargo.toml`:** Add a lean release profile:
  ```toml
  [profile.release]
  lto = "thin"
  codegen-units = 1
  strip = "symbols"
  ```

## 7. Release Semantics & Publishing

The workflow uses `permissions: contents: write` and publishes via `gh release`:

- **Rolling `main` / `workflow_dispatch` builds:**
  - Single rolling GitHub Release tagged **`vd-cli-latest`** (`--prerelease`, title `vd-cli (latest main)`).
  - Moves/updates tag `vd-cli-latest` to the built commit SHA.
  - Stamps `VD_CLI_BUILD_VERSION="<pkg-version>+<short-sha>"` (e.g. `0.1.0+abc1234`).
  - Refreshes release notes with commit SHA, UTC build date, `SHA256SUMS.txt` contents, and quick install instructions.
  - Uploads all 5 assets with `--clobber` so operators have one stable download URL without cluttering Releases.
- **Tagged `v*` releases (e.g. `v0.2.0`):**
  - Immutable official GitHub Release (`--latest`, non-prerelease).
  - Stamps `VD_CLI_BUILD_VERSION="${GITHUB_REF_NAME#v}"`.
  - Uses generated release notes plus `SHA256SUMS.txt` and install instructions.
  - Uploads all 5 assets.

Actions versions (Node 24 native & SHA-256 Git repository compatible):
- `actions/checkout@v7`
- `actions/setup-node@v7`
- `actions/upload-artifact@v7`
- `actions/download-artifact@v7`
- `dtolnay/rust-toolchain@stable`
- `Swatinem/rust-cache@v2`

## 8. Standalone Portability Smoke Tests

Run in the `build-binaries` job after archiving each target:

- **Native targets (`windows-latest`, `ubuntu-latest`, `macos-latest` arm64):**
  1. Extract the release archive into a fresh temp directory outside the git checkout.
  2. Run `vd-cli --version` and assert stdout contains the expected `VD_CLI_BUILD_VERSION`.
  3. Run `vd-cli --help` and assert exit code `0`.
  4. Start `vd-cli run --headless --no-firebase --url ws://127.0.0.1:1 --local-ws 127.0.0.1:19123 --checkpoint <tmp>/cp.json --capture-out <tmp>/cap.jsonl --export <tmp>/out.json`.
  5. Probe:
     - `GET http://127.0.0.1:19123/health` → `200 OK`
     - `GET http://127.0.0.1:19123/overlay` → `200 OK` and response body contains `<div id="app">`
     - Referenced `/assets/*.js` and `/assets/*.css` extracted from `/overlay` HTML → `200 OK`
  6. Stop the background process cleanly.
- **Cross-compiled target (`x86_64-apple-darwin` on `macos-latest`):**
  1. Extract the archive into a temp directory.
  2. Assert `file <bin>` reports Mach-O `x86_64`.
  3. Assert the embedded web bundle marker (`<div id="app">` / overlay HTML signature) is present in the binary bytes.

## 9. Generic Documentation (`docs/deployment.md`)

Add a generic **"Installing `vd-cli` (Prebuilt Binaries)"** section covering:
- Downloading from GitHub Releases (`vd-cli-latest` rolling prerelease or tagged `v*` releases).
- Verifying archives against `SHA256SUMS.txt` (PowerShell `Get-FileHash`, `sha256sum -c`, `shasum -a 256 -c`).
- Windows extraction (`.zip`) + SmartScreen note.
- Linux extraction (`.tar.gz`) + `chmod +x vd-cli`.
- macOS extraction (`.tar.gz`) + Gatekeeper `xattr -d com.apple.quarantine ./vd-cli` note.
- Quick post-install check (`vd-cli --version` and confirming `/overlay` responds when running locally).

Keep all documentation 100% generic (no organization-specific names or URLs).

## 10. Non-Goals / Out of Scope

- Code signing, Apple notarization, or Windows Authenticode certificates.
- Package managers (Homebrew, Scoop, Winget, AUR).
- Self-updating `vd-cli` subcommand.
- Linux ARM64 or `musl` static builds.

## 11. Acceptance Criteria

- [ ] Overlay CSS rules live in `web/src/overlay/overlay.css`, imported after `./style.css` in `web/src/main.ts`, with zero visual or cascade regressions.
- [ ] `crates/vd-sinks/build.rs` tracks `web/dist` contents for Cargo rebuild freshness and fails cleanly when `VD_REQUIRE_EMBEDDED_WEB=1` and `web/dist/index.html` is missing.
- [ ] `vd-cli --version` reports `VD_CLI_BUILD_VERSION` when set at build time, otherwise `CARGO_PKG_VERSION`, covered by unit tests.
- [ ] Root `Cargo.toml` configures `[profile.release]` (`lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`).
- [ ] `.github/workflows/release-vd-cli.yml` enforces the exact CLI/overlay path filter, builds all 4 target archives + `SHA256SUMS.txt`, runs standalone smoke tests on all 3 native OSes + architecture/marker check on macOS `x86_64`, and publishes rolling `vd-cli-latest` (on `main`/`workflow_dispatch`) or immutable `v*` releases.
- [ ] `docs/deployment.md` documents generic prebuilt installation, checksum verification, and OS security notes.
- [ ] All Rust, Web, LF line-ending, and YAML checks pass, and a live `release-vd-cli.yml` run publishes valid assets on GitHub Releases.
