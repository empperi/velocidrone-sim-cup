# Specification: Firebase Production CI/CD, Hosting Hardening & FPV Finland Integration Contract

## 1. Goal & Locked Architecture Decisions
Establish automated CI verification and keyless production deployments to Firebase Hosting and Realtime Database (RTDB) rules, harden the production web build and empty-state UX, document a generic reusable deployment runbook, and publish the dedicated cross-repo RTDB integration contract for the separate FPV Finland website repository.

Locked-in design choices:
1. **Separate Firebase Project & Generic Software:** Deploy to a dedicated Firebase project (isolating Hosting, RTDB rules, IAM permissions, and billing from any parent organization website). Keep the Sim Cup software, HTML metadata, CI/CD workflows, and `docs/deployment.md` completely generic and reusable for any community—no FPV Finland branding or domain hardcoded in code or workflows.
2. **Cross-Repo Integration Exception:** `docs/fpvfinland-integration.md` is the dedicated, site-specific integration guide for the separate FPV Finland website repository consuming public RTDB JSON/SSE endpoints (`/live/meta.json`, `/cups.json`) directly cross-origin (`Access-Control-Allow-Origin: *`).
3. **Keyless GitHub Actions Auth (OIDC):** Authenticate using Google Cloud **Workload Identity Federation (WIF)** via `google-github-actions/auth@v2` (`create_credentials_file: true`, default) and deploy with `npx --yes firebase-tools deploy --only hosting,database --project "${{ vars.FIREBASE_PROJECT_ID }}" --non-interactive`. Do **not** use deprecated `FIREBASE_TOKEN` or long-lived Service Account JSON keys.
4. **CI & Deploy Triggers:** Run full CI (Rust, Web, Python, Firebase JSON/rules validation) on pushes/PRs to `main`, and run production deploy on `main` pushes and manual `workflow_dispatch` only (no PR preview channels).
5. **Production Demo-Data Opt-Out:** Exclude `data/cups/2026-demo` from production builds via `VITE_DISABLE_STATIC_CUP_DATA=true`, while keeping local dev, emulator, embedded `vd-cli`, and test behavior unchanged by default.
6. **`vd-cli` Production Auth Out of Scope:** Auto-refreshing OAuth2 / Firebase Auth credentials for multi-hour `vd-cli` live events are deferred to a follow-up track and documented as an operational caveat in `docs/deployment.md`.

---

## 2. Phase 1 — Production Web Hardening (`web/`)

### 2.1 Static Cup Data Production Opt-Out (`web/src/plugins/cupDataPlugin.ts`)
- Add a pure helper `shouldLoadStaticCupData(env: Record<string, string | undefined>): boolean`:
  - Returns `false` when `VITE_DISABLE_STATIC_CUP_DATA` (trimmed, case-insensitive) is `'true'` or `'1'`.
  - Returns `true` otherwise (default behavior preserved for local dev, emulator, embedded `vd-cli`, and unit tests).
- In `cupDataPlugin().load()`, when `shouldLoadStaticCupData(process.env)` is `false`, emit `export const cupDatasets = [];` instead of reading `data/cups/`.
- Update the empty-state copy in `web/src/views/CupStandingsView.vue` from developer instructions (`Add a cup configuration under data/cups/...`) to public spectator-friendly copy:
  - Heading: `No Cup Seasons Published Yet`
  - Description: `Season standings will appear here once the first round is configured.`

### 2.2 Empty Production RTDB `/live` -> Offline State
Fix the empty-database startup state where a fresh production RTDB returning `null` for `/live.json` causes `/live` to show a pulsing green **Live** badge (`Stream connected — awaiting event metadata`) instead of the Offline card:
- `web/src/adapters/types.ts`: Change `RaceFeedCallbacks.onMeta` to `(meta: LiveEventMeta | null) => void`.
- `web/src/adapters/fakeAdapter.ts`: Change `FakeRaceFeedAdapter.emitMeta` to `(meta: LiveEventMeta | null): void`.
- `web/src/adapters/firebaseRtdbAdapter.ts`:
  - When `path === '/'` and `data === null`: call `callbacks.onMeta(null)` and `callbacks.onActiveHeat(null)`.
  - When `path === '/'` and `isRecord(data)` and `(data.meta === null || (isPut && data.meta === undefined))`: call `callbacks.onMeta(null)`.
  - When `path === '/meta'` and `data === null`: call `callbacks.onMeta(null)`.
- `web/src/composables/useLiveRaceFeed.ts`:
  - Track `receivedEmptyMeta` (`shallowRef(false)`).
  - On `onMeta(null)`: clear `meta`, `bracket`, and `activeHeat` to `null`, reset monotonicity watermarks, and set `receivedEmptyMeta.value = true`.
  - On non-null `onMeta(nextMeta)`: set `receivedEmptyMeta.value = false`.
  - On `onConnectionChange(true)`: reset `receivedEmptyMeta.value = false` and watermarks.
  - Update `deriveLiveStatus(connected, hasConnectedOnce, meta, receivedEmptyMeta)`: return `'offline'` when `receivedEmptyMeta` is `true` (so `/live` displays the Offline card on an empty production RTDB and `/overlay` stays cleanly transparent).

### 2.3 HTML Metadata (`web/index.html`)
- Add generic public metadata for `Velocidrone Sim Cup` (no organization-specific branding):
  - `<meta name="description" ...>`
  - `<meta property="og:title" content="Velocidrone Sim Cup" />`
  - `<meta property="og:description" ...>`
  - `<meta property="og:type" content="website" />`

---

## 3. Phase 2 — Firebase Hosting & Project Configuration (`firebase.json`, `.firebaserc`, `database.rules.json`)
- **`.firebaserc`:** Keep `"default": "demo-velocidrone-sim-cup"` untouched so local `firebase emulators:start` works offline without credentials or risk of accidental production deploys.
- **`firebase.json`:** Add production `hosting.headers`:
  - `source: "**/*.html"` and `source: "/"`: `Cache-Control: no-cache, no-store, must-revalidate`
  - `source: "/assets/**"`: `Cache-Control: public, max-age=31536000, immutable`
  - `source: "**"`:
    - `X-Content-Type-Options: nosniff`
    - `Referrer-Policy: strict-origin-when-cross-origin`
    - Deliberately omit `X-Frame-Options: DENY` to leave future FPV Finland website embedding options open.
- Preserve existing `database.rules` (`database.rules.json`), `hosting.public` (`web/dist`), SPA `rewrites` (`** -> /index.html`), and `emulators` ports (`9005`, `5000`, `4000`, `singleProjectMode: true`).

---

## 4. Phase 3 — GitHub Actions CI & Production Deploy Workflows (`.github/workflows/`)

### 4.1 `.github/workflows/ci.yml`
- **Triggers:** `push` to `main`, `pull_request` to `main`, `workflow_dispatch`.
- **Concurrency:** Cancel in-progress PR runs; never cancel `main`.
- **Permissions:** `contents: read`.
- **Jobs (`ubuntu-latest`):**
  - `web`: Node 22 + npm cache (`web/package-lock.json`), `npm --prefix web ci`, `lint`, `typecheck`, `test -- --run`, and production build (`VITE_DISABLE_STATIC_CUP_DATA=true npm --prefix web run build`).
  - `rust`: `dtolnay/rust-toolchain@stable` (`rustfmt`, `clippy`) + `Swatinem/rust-cache@v2`, `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`.
  - `python-sim`: Python 3.12, `python -m unittest discover -s scripts/tests -v`.
  - `firebase-config`: Validates `firebase.json`, `.firebaserc`, and `database.rules.json` parse as valid JSON and asserts that `database.rules.json` keeps root `.read: false`, `.write: false`, and public read / `auth != null` write on both `live` and `cups`.

### 4.2 `.github/workflows/firebase-deploy.yml`
- **Triggers:** `push` to `main` (paths: `web/**`, `firebase.json`, `database.rules.json`, `.github/workflows/firebase-deploy.yml`) + `workflow_dispatch`.
- **Concurrency:** `{ group: firebase-deploy-production, cancel-in-progress: false }`.
- **Permissions:** `{ contents: read, id-token: write }`.
- **Environment:** `production` (no hardcoded deployment URL in workflow YAML; optionally configured in GitHub Environment settings).
- **Steps:**
  1. `actions/checkout@v4`.
  2. Fail fast with a clear error message if `vars.FIREBASE_PROJECT_ID`, `vars.GCP_WORKLOAD_IDENTITY_PROVIDER`, or `vars.GCP_SERVICE_ACCOUNT` is unset.
  3. `actions/setup-node@v4` (Node 22 + npm cache on `web/package-lock.json`).
  4. `npm --prefix web ci`, `lint`, `typecheck`, `test -- --run`.
  5. `npm --prefix web run build` with `VITE_DISABLE_STATIC_CUP_DATA: "true"` and optional `VITE_FIREBASE_RTDB_URL: ${{ vars.VITE_FIREBASE_RTDB_URL }}` (when unset, `/__/firebase/init.json` auto-discovers the RTDB URL at runtime on Firebase Hosting).
  6. `google-github-actions/auth@v2` with `workload_identity_provider: ${{ vars.GCP_WORKLOAD_IDENTITY_PROVIDER }}` and `service_account: ${{ vars.GCP_SERVICE_ACCOUNT }}` (automatically writes `GOOGLE_APPLICATION_CREDENTIALS`).
  7. `npx --yes firebase-tools deploy --only hosting,database --project "${{ vars.FIREBASE_PROJECT_ID }}" --non-interactive`.

---

## 5. Phase 4 — Documentation & FPV Finland Integration Contract (`docs/`, `README.md`)
- **`docs/deployment.md`:** Generic, reusable step-by-step operator guide (no organization-specific branding hardcoded) covering:
  - Creating a dedicated Firebase project (recommending the RTDB region closest to your pilots, e.g., `europe-west1`).
  - Enabling Hosting, Realtime Database, and Firebase Management API.
  - Setting up GCP Workload Identity Federation via `gcloud` with least-privilege IAM roles (`roles/firebasehosting.admin`, `roles/firebasedatabase.admin`, `roles/firebaserules.admin`, `roles/serviceusage.apiKeysViewer`, `roles/serviceusage.serviceUsageConsumer`, and repo-scoped `roles/iam.workloadIdentityUser`).
  - Configuring GitHub repository/environment variables (`FIREBASE_PROJECT_ID`, `GCP_WORKLOAD_IDENTITY_PROVIDER`, `GCP_SERVICE_ACCOUNT`, optional `VITE_FIREBASE_RTDB_URL`).
  - Binding a custom subdomain (e.g., `simcup.example.org`) in Firebase Hosting (DNS TXT verification, A records, managed SSL provisioning).
  - Operational caveat documenting that `vd-cli` production auto-refreshing OAuth2/Firebase Auth is deferred to a follow-up track.
- **`docs/fpvfinland-integration.md`:** Explicit exception to the generic software rule—dedicated cross-repo contract for the FPV Finland main website repository covering:
  - Public RTDB endpoints (`/live/meta.json`, `/cups.json`, `/cups/<cupId>/config.json`, `/cups/<cupId>/races.json`).
  - Exact JSON payload schemas and field types.
  - RTDB `null`, omitted empty arrays, and numeric-keyed object normalization caveats.
  - CORS behavior (`Access-Control-Allow-Origin: *`).
  - Lightweight `fetch()` vs `EventSource` SSE recommendations (avoid subscribing to high-frequency `/live/active_heat.json` on the main site).
  - Canonical deep links into `https://simcup.fpvfinland.fi/` and `https://simcup.fpvfinland.fi/live`.
- **`README.md`:** Add a concise Production Deployment & Integration section linking to `docs/deployment.md` and `docs/fpvfinland-integration.md`, and noting `VITE_DISABLE_STATIC_CUP_DATA=true`.

---

## 6. Non-Negotiable Code & Verification Constraints
- Pure functional core / thin imperative I/O shell; maximum 1 level of `if`/`match` nesting; zero `continue` or `break`.
- TypeScript/Vue strict ESLint (`max-depth: 1`, `complexity: 8`, `max-lines-per-function: 45`, no `Date.now()`/`performance.now()` outside `web/src/clock.ts`).
- Separate `tests/` files only; strictly `LF` (`\n`) line endings.
- All Rust (`fmt`, `clippy`, `test`), Web (`lint`, `typecheck`, `test`, `build` both default and `VITE_DISABLE_STATIC_CUP_DATA=true`), Python (`unittest`), and Firebase JSON/rules verification gates must pass before closing the track.
