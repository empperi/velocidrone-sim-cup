# Execution Plan: Track 13 (`firebase_cicd_deploy_20261219`)

Follow TDD strictly for every code change (write failing tests first, confirm failure, implement minimal modular code passing all invariants, then verify format/lint/typecheck/test/build gates).

## Phase 1: Production Web Hardening (`web/`, TDD)
- [x] Write failing tests first:
  - `web/tests/cupDataPlugin.test.ts`: verify `shouldLoadStaticCupData` returns `false` for `'true'`, `'TRUE'`, `' 1 '`, `'1'` and `true` for unset, empty, `'false'`, or `'0'`; verify `cupDataPlugin().load()` emits `export const cupDatasets = [];` when disabled.
  - `web/tests/adapters.test.ts`: verify `FirebaseRtdbAdapter` calls `onMeta(null)` (and `onActiveHeat(null)` on root `null`) for `path === '/'` with `null` data, `path === '/'` object missing `meta` on `put` or with `meta: null`, and `path === '/meta'` with `null` data.
  - `web/tests/useLiveRaceFeed.test.ts`: verify `onMeta(null)` clears `meta`, `bracket`, and `activeHeat`, resets watermarks, and transitions `status` to `'offline'`; verify subsequent non-null `onMeta(...)` or reconnect resets `receivedEmptyMeta` back to active live state.
  - `web/tests/views.test.ts`: verify `CupStandingsView` empty state shows spectator-friendly copy (`No Cup Seasons Published Yet`) without developer `data/cups/` instructions, and `LiveRaceView` renders `live-offline` when connected to an empty `/live` (`onMeta(null)`).
- [x] Implement Web changes cleanly with max 1-level nesting and zero `Date.now()` outside `web/src/clock.ts`:
  - `web/src/plugins/cupDataPlugin.ts` (`shouldLoadStaticCupData` + opt-out in `load()`).
  - `web/src/views/CupStandingsView.vue` (public empty-state copy).
  - `web/src/adapters/types.ts`, `web/src/adapters/fakeAdapter.ts`, `web/src/adapters/firebaseRtdbAdapter.ts`.
  - `web/src/composables/useLiveRaceFeed.ts`.
  - `web/index.html` (generic `Velocidrone Sim Cup` `meta description`, `og:title`, `og:description`, `og:type`).
- [x] Verify Web gates:
  - `npm --prefix web run lint`
  - `npm --prefix web run typecheck`
  - `npm --prefix web test -- --run`
  - `VITE_DISABLE_STATIC_CUP_DATA=true npm --prefix web run build` (confirm demo cup data is omitted from bundle)
  - `npm --prefix web run build` (restore default embedded `web/dist/` build)

## Phase 2: Firebase Hosting & Project Hardening (`firebase.json`)
- [x] Keep `.firebaserc` `"default": "demo-velocidrone-sim-cup"` intact for safe local emulator usage.
- [x] Update `firebase.json` to add `hosting.headers` (`no-cache, no-store, must-revalidate` for `/` and `**/*.html`; immutable 1-year cache for `/assets/**`; `X-Content-Type-Options: nosniff` and `Referrer-Policy: strict-origin-when-cross-origin` for `**`, omitting `X-Frame-Options: DENY`), preserving `database.rules`, `hosting.public`, SPA `rewrites`, and `emulators` ports.
- [x] Verify `firebase.json`, `.firebaserc`, and `database.rules.json` parse cleanly and satisfy security rule invariants (root deny, public read / `auth != null` write on `live` and `cups`).

## Phase 3: GitHub Actions CI & Production Deploy Workflows (`.github/workflows/`)
- [x] Author `.github/workflows/ci.yml` (`push`/`pull_request` to `main`, `workflow_dispatch`, concurrency canceling only PR runs, `contents: read`): `web`, `rust`, `python-sim`, and `firebase-config` jobs.
- [x] Author `.github/workflows/firebase-deploy.yml` (generic, no org/domain hardcoding; `push` to `main` filtered to web/firebase/workflow paths + `workflow_dispatch`, non-canceling `production` concurrency, `id-token: write`, fail-fast env var validation, Web checks + `VITE_DISABLE_STATIC_CUP_DATA=true` build with optional `VITE_FIREBASE_RTDB_URL`, `google-github-actions/auth@v2` WIF OIDC, `npx --yes firebase-tools deploy --only hosting,database --project "${{ vars.FIREBASE_PROJECT_ID }}" --non-interactive`).
- [x] Validate both workflow YAML files syntactically and double-check permissions, secrets/vars usage, and pinned action tags.

## Phase 4: Deployment Runbook, FPV Finland Integration Contract & Final Verification (`docs/`, `README.md`)
- [x] Author `docs/deployment.md` (generic reusable guide: separate Firebase project setup recommending nearest RTDB region e.g. `europe-west1`, Hosting/RTDB/Management API enablement, `gcloud` WIF setup with least-privilege IAM roles, GitHub variables, custom subdomain & SSL, and `vd-cli` production auth follow-up caveat).
- [x] Author `docs/fpvfinland-integration.md` (explicit FPV Finland site-integration exception: cross-repo public RTDB endpoints, JSON schemas, `null`/empty-array/numeric-key normalization notes, CORS, `fetch()` vs SSE recommendations, and canonical `simcup.fpvfinland.fi` deep links).
- [x] Update `README.md` with links to `docs/deployment.md` and `docs/fpvfinland-integration.md`, plus `VITE_DISABLE_STATIC_CUP_DATA=true` build note.
- [x] Run full local verification gates:
  - `cargo fmt --all -- --check`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo test --workspace`
  - `npm --prefix web run lint`
  - `npm --prefix web run typecheck`
  - `npm --prefix web test -- --run`
  - `npm --prefix web run build`
  - `python -m unittest discover -s scripts/tests -v`
  - Firebase JSON/rules invariant check
- [x] Close Track 13 (`[x]` in `conductor/tracks.md`, `"status": "completed"` in `metadata.json`) after user confirmation.
