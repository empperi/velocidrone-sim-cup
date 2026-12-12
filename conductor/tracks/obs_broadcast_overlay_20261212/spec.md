# Specification: OBS Broadcast Overlay & Embedded Local Web Serving

## 1. Goal & Approved Architecture Decisions
Deliver a broadcast-grade, transparent `1920×1080` OBS Studio Browser Source overlay (`/overlay`) backed directly by `vd-cli` (via `rust-embed` of `web/dist/`) so streamers need **zero Node.js setup**—just run `vd-cli` and point OBS Browser Source to `http://127.0.0.1:9000/overlay`.

Locked-in design choices:
1. **HUD Scope & Phase Automation:** Auto-switching broadcast suite:
   - Compact F1/DCL-style live position tower + countdown banner during heats (`raceActive`, `countdown !== null`, or active heat pilots).
   - Automatic intermission cards between heats (`Finals` Call-to-Grid / Current Final Standings with bump-up cutline, or compact Top-10 `Time Trials` standings).
   - Clean fade-out to **100% transparent** when offline or `LobbySetup` (never showing error panels or chrome on stream).
   - Explicit scene overrides via `?scene=auto|hud|bracket|tt`.
2. **Embedded Zero-Node Serving (`rust-embed`):** Embed `web/dist/` inside `crates/vd-sinks` so `vd-cli` serves `/overlay`, `/live`, `/`, and hashed `/assets/*` directly from `127.0.0.1:9000` (while keeping Vite `:5173/overlay` and Firebase Hosting `:5000/overlay` working identically).
3. **Host-Matched Telemetry Transport:** Connect to unthrottled local `WebSocket` (`ws://<location.host>/ws` when served from `vd-cli`, or `ws://<hostname>:9000/ws` when `?source=local`) and Firebase RTDB when served from Hosting (`/__/firebase/init.json` or `VITE_FIREBASE_RTDB_URL`), always overridable with `?ws=...` or `?rtdb=...`.
4. **URL Layout Tuning & Browser Preview:** Support `?scene=auto|hud|bracket|tt`, `?anchor=left|right`, `?scale=0.5..2.0`, `?bg=checker` (transparency checkerboard in normal browsers), and `?demo=1` (deterministic sample broadcast data so streamers can position OBS sources without running Velocidrone).

---

## 2. Web UI Requirements (`web/`)

### 2.1 Chromeless Transparent Route (`/overlay`)
- Add `/overlay` (`name: 'obs-overlay'`, `component: OverlayView`, `meta: { chromeless: true }`) to `web/src/router.ts`.
- Update `web/src/App.vue`:
  - Detect `route.meta.chromeless === true`.
  - On chromeless routes: omit `.app-shell` and `<header class="top-nav">`, render `<RouterView />` directly, and avoid opening unnecessary `/cups` SSE streams (passing `{ search: '?source=static' }` or deferring Cup SSE subscription when chromeless).
  - Toggle an `overlay-mode` class on `document.documentElement` and `document.body` while mounted/navigated onto `/overlay` (and clean it up when navigating away), enforcing `background: transparent !important; overflow: hidden;` with zero page chrome or scrollbars.

### 2.2 Pure Overlay Logic & Transport Selection (`web/src/overlay/`)
- **`web/src/overlay/overlayHelpers.ts`:**
  - `OverlayScene = 'auto' | 'hud' | 'bracket' | 'tt'`
  - `OverlayAnchor = 'left' | 'right'`
  - `OverlayDisplayMode = 'hidden' | 'heat-tower' | 'final-card' | 'tt-card' | 'bracket-full'`
  - `OverlayOptions { scene, anchor, scale, checkerBg, demo }`
  - `parseOverlayOptions(search: string): OverlayOptions` — validates/normalizes enum values and clamps `scale` to `0.5..2.0` (default `1`).
  - `resolveOverlayMode(options, status, meta, bracket, activeHeat): OverlayDisplayMode`:
    - When `?demo=1`: defaults to live/heat showcase (respecting `?scene=` overrides).
    - When `status !== 'live'` (unless `?demo=1`): returns `'hidden'`.
    - When `scene === 'bracket'`: returns `'bracket-full'` if bracket has Finals (else `'hidden'`).
    - When `scene === 'tt'`: returns `'tt-card'` if Time Trials have entries (else `'hidden'`).
    - When `scene === 'hud'` or `'auto'`: returns `'heat-tower'` when an active heat has pilots / countdown / `raceActive`; otherwise returns `'final-card'` in Finals phases (or `'eventCompleted'`), `'tt-card'` in Time Trials when entries exist, or `'hidden'` in `LobbySetup` / empty state.
  - `selectOverlayAdapter(search: string, location: { host: string; hostname: string; protocol: string }, envRtdbUrl?: string): RaceFeedAdapter`:
    - `?demo=1` -> deterministic local `DemoOverlayAdapter` (no network sockets).
    - `?ws=...` -> `LocalWebSocketAdapter({ url })`.
    - `?source=local` -> `LocalWebSocketAdapter({ url: ws://${hostname}:9000/ws })`.
    - `?rtdb=...` or non-empty `envRtdbUrl` -> `FirebaseRtdbAdapter({ rtdbUrl })`.
    - Otherwise -> `LocalWebSocketAdapter({ url: ${wsProto}//${host}/ws })` (automatically connects to `vd-cli` when served from `http://127.0.0.1:9000/overlay`).
- **`web/src/overlay/overlayDemoData.ts`:**
  - Deterministic broadcast fixture (`LiveEventMeta`, `LiveBracketState`, `LiveActiveHeat`) containing realistic 6-pilot Time Trials, multi-final bump-up bracket (`A-Final`, `B-Final`), and active heat state with zero `Date.now()` calls.

### 2.3 Broadcast Components (`web/src/components/overlay/` & `web/src/views/OverlayView.vue`)
- **`OverlayPositionTower.vue`:**
  - Compact F1/DCL-style vertical timing tower (`~360px` wide) with translucent dark glass (`rgba(8, 12, 20, 0.84)` + crisp border + subtle blur).
  - Header pill showing event title eyebrow, heat/Final badge (`B-FINAL · HEAT 4/5` or `TIME TRIALS · HEAT 2`), and pulsing `LIVE` dot.
  - `<TransitionGroup>` FLIP-animated pilot rows showing podium rank chip (`P1..P6`), 4px left team/quad accent bar via `normalizePilotColor(pilot.colour)`, pilot name, current lap (`L2`), tabular gap/status (`LEADER`, `+0.412s` via `recordGateSplits` + 2.5s `heldGaps` retention, `+1L`, `FIN`), and subtle `+LAP` / `FINISH!` flash sweep reusing `detectLapCompletions`.
  - Centered broadcast Countdown pill (`5..4..3..2..1..0`) when `heat.countdown !== null`.
- **`OverlayStagingCard.vue`:**
  - Between-heats card (`~420px` wide) displaying:
    - During Finals/Completed: active Final label, heat progress (`Heats 2/5`), `UP NEXT · CALL TO GRID` / `FINAL STANDINGS` header, ranked pilots with origin badge (`PROMOTED` / `TT #N`), points total, and an emerald dashed **BUMP-UP CUTLINE** (`Top K Advance`) below `node.advanceCount`.
    - During Time Trials: compact Top-10 qualifying leaderboard (`#1..#10`, pilot, `3L`/`2L`/`1L` metric, delta to P1).
- **`OverlayBracketCard.vue`:**
  - Full Finals A–Z progression ladder (`?scene=bracket`) with active Final highlight, heat counts, and bump-up cutline indicators.
- **`OverlayView.vue`:**
  - Full-viewport `100vw × 100vh` transparent broadcast stage supporting `--overlay-scale`, left/right anchor positioning (`left: 48px` vs `right: 48px`, `top: 40px`), optional `?bg=checker` transparency grid preview, and smooth `<Transition>` phase crossfades.

---

## 3. Rust `vd-sinks` Embedded Web Asset Serving (`crates/vd-sinks/`)

### 3.1 Dependencies & Module Structure
- Add `rust-embed = { version = "8", features = ["interpolate-folder-path"] }` to `crates/vd-sinks/Cargo.toml`.
- Add `crates/vd-sinks/src/overlay_assets.rs` and re-export `content_type_for_path`, `resolve_spa_asset_path` in `crates/vd-sinks/src/lib.rs`.

### 3.2 Asset Routing, Security & Caching
- Embed `$CARGO_MANIFEST_DIR/../../web/dist` into `EmbeddedWebAssets` using `#[allow_missing = true]` so workspace builds still compile cleanly if `web/dist/` hasn't been built yet (returning `503 Service Unavailable` with a clear `"web bundle not embedded; run npm --prefix web run build"` message when `index.html` is missing).
- Pure `resolve_spa_asset_path(raw_path: &str) -> Option<String>`:
  - Rejects `..` path traversal segments or backslashes.
  - Strips leading `/`.
  - If empty or `/` -> `Some("index.html")`.
  - If the cleaned path contains an asset extension (or starts with `assets/` and has a `.`), returns `Some(cleaned_path)` cleanly so missing static files return `404` instead of HTML.
  - For extensionless SPA routes (`/overlay`, `/live`, `/races/01-opener`, `/cups/2026-demo/races/01-opener`), returns `Some("index.html")`.
- Pure `content_type_for_path(path: &str) -> &'static str`:
  - Handles `.html`, `.js`, `.mjs`, `.css`, `.svg`, `.png`, `.ico`, `.json`, `.woff2`, `.woff`, `.map`, defaulting to `"application/octet-stream"`.
- HTTP cache headers:
  - `assets/*`: `Cache-Control: public, max-age=31536000, immutable`.
  - `index.html`: `Cache-Control: no-cache`.
- Wire fallback/asset handler into `build_router(hub: LocalLiveHub)` in `crates/vd-sinks/src/local_ws.rs`, keeping `/health`, `/api/snapshot`, and `/ws` strictly prioritized and preserving `CorsLayer::permissive()`.

---

## 4. Documentation, Invariants & Verification
- Update root `README.md` with a concise **OBS Broadcast Overlay** section (`http://127.0.0.1:9000/overlay`, `1920×1080`, query params `?scene=`, `?anchor=`, `?scale=`, `?demo=1`).
- Adhere strictly to all non-negotiable Rust & TS/Vue invariants:
  - Pure functional core / thin I/O shell; max 1 level of `if`/`match` nesting; zero `continue` or `break`.
  - Rust: `missing_docs`, `unwrap_used`, `expect_used`, `panic`, `indexing_slicing`, `cognitive_complexity`, `too_many_lines`.
  - TypeScript/Vue: `max-depth: 1`, `complexity: 8`, `max-lines-per-function: 45`, explicit return types, no `Date.now()`/`performance.now()` outside `web/src/clock.ts`.
  - Separate `tests/` files only; strictly `LF` (`\n`) line endings.
- Build order invariant: build `web/dist/` (`npm --prefix web run build`) **before** compiling `vd-cli` release binary so `rust-embed` captures the final overlay bundle.
- Verify all automated checks (`npm run lint`, `npm run typecheck`, `npm test -- --run`, `npm run build`, `cargo fmt`, `cargo clippy`, `cargo test --workspace`, `cargo build --release -p vd-cli`) AND run a live smoke check fetching `GET /overlay`, embedded `/assets/*.js` & `/assets/*.css`, `GET /api/snapshot`, and `GET /ws` from `vd-cli`.
