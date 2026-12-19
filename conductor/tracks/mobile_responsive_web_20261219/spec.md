# Specification: Mobile-Responsive Web Layout (`<= 640px`)

## 1. Goal & Locked Design Decisions
Eliminate horizontal page scrolling and cramped tables on phone screens (`360px–430px`, breakpoint `@media (max-width: 640px)`) while preserving the existing desktop dashboard layout unchanged and keeping the `1920x1080` OBS broadcast `/overlay` **100% untouched**.

Locked-in design choices:
1. **Single Responsive DOM Pattern (Zero Duplicate Vue Logic):** Keep the existing semantic `<table>` markup for desktop (`> 640px`) and transform rows into compact stacked cards on mobile (`<= 640px`) using CSS Grid + `data-label` attributes (`responsive-table` / `mobile-card-table`), preserving `<TransitionGroup name="row-move">`, lap/finish flash animations, fastest-lap purple highlighting, and existing Vitest selectors.
2. **Cup Standings Exception (Multi-Round Scalability):** Keep `CupStandingsView.vue` as a scrollable table inside `.table-wrap` on mobile, with **sticky `Pos` and `Pilot` columns** and subtle right-edge fade/shadow styling so seasons with 10+ rounds remain compact and easy to scan without causing *page-level* horizontal overflow.
3. **OBS Overlay Untouched:** Do **not** alter any `.overlay-*` rules or `Overlay*.vue` / `OverlayView.vue` components.
4. **Visual Viewport Verification:** Verify rendered `375×812` and `390×844` phone viewports via the browser subagent against the local Vite preview/dev build (using existing fixtures / `scripts/sim_server.py` or test pages) confirming zero page-level horizontal overflow (`document.documentElement.scrollWidth <= window.innerWidth`).

---

## 2. Component & CSS Requirements

### 2.1 Shared Mobile Chrome & Spacing (`web/src/style.css`, `@media (max-width: 640px)`)
- `.app-shell`: tighter horizontal padding (`0.75rem 0.65rem 2rem`).
- `.top-nav`: compact padding (`0.7rem 0.85rem`), gap `0.6rem`, ensure `.nav-links` wraps cleanly or fills compact row without overflowing.
- `.panel`: tighter padding (`0.9rem 0.85rem`), margin-bottom `0.9rem`, border-radius `12px`.
- `.page-title`: scale down to `1.32rem` (`line-height: 1.2`).
- `.panel-title`: `1.02rem`.
- `.stat-strip` & `.status-stat-grid`: crisp 2-column grid (`grid-template-columns: repeat(2, minmax(0, 1fr))`, gap `0.55rem`) with slightly tighter `.stat-tile` padding.
- Long callout badges (e.g., `.badge-fastest-lap`, `.badge-live` in tight headers): allow wrapping cleanly via a helper class or mobile rule (`white-space: normal; max-width: 100%;`) so `Fastest Race Lap: <LongName> · 17.410s` never forces horizontal scroll.
- `html, body` (outside `.overlay-mode`): prevent accidental horizontal bleed from animations (`overflow-x: clip`).

### 2.2 `ActiveHeatTable.vue` (`<= 640px` Compact Heat Cards)
- Desktop (`> 640px`): unchanged 7-column fixed-layout `.heat-table`.
- Mobile (`<= 640px`):
  - Override `.heat-table` `min-width: 0; table-layout: auto;` and hide `<colgroup>` / `<thead>`.
  - Render each `.heat-pilot-row` as a clean 2-row card:
    - **Top row:** Position pill (`P1`) · color swatch + pilot name (truncated with ellipsis) + optional `+LAP`/`FINISH!` pop badge · `Flying`/`Finished` status badge aligned right.
    - **Bottom metrics row:** Compact 4-column telemetry strip (`Lap`, `Gate`, `Time`, `Gap`) with subtle uppercase micro-labels from `data-label` attributes and tabular monospace numbers (`font-variant-numeric: tabular-nums`).
  - Preserve `.is-lap-flash` and `.is-finish-flash` left-edge glow and background flash animations on the card.
  - Ensure **zero** horizontal scrollbar even with long pilot names at `360px` width.

### 2.3 `TimeTrialTable.vue` (`<= 640px` Compact Qualifying Cards)
- Add `responsive-table` class and `data-label` attributes on each `<td>`.
- Mobile (`<= 640px`):
  - **Top row:** Rank pill (`#1`) · Pilot name · Tier badge (`3L`, `1L`, etc.).
  - **Bottom metrics row:** `Qualifying Time`, `Gap`, `Best Lap`, `Runs` in a compact wrapped grid with uppercase micro-labels.
  - Preserve the collapsible header toggle on `/live` during Finals.

### 2.4 `FinalRaceSummary.vue` (`<= 640px` Primary & Secondary Cards)
- Primary **Final Race Standings** table:
  - **Top row:** Rank pill (`#1`) · Pilot name · Final label badge (`A-Final`).
  - **Bottom metrics row:** `Points` and `Best Race Lap` (preserving purple `.is-fastest-lap` border/tint and `FL` badge).
- Secondary **Time Trials** table:
  - **Top row:** Rank pill (`#1`) · Pilot name.
  - **Bottom metrics row:** `3-Lap` and `Best Lap` side-by-side.
- Ensure `[data-testid="champion-pill"]` and `[data-testid="fastest-race-lap-callout"]` wrap cleanly within `360px` cards.

### 2.5 `RaceDetailView.vue` (`<= 640px` Overall Classification Cards)
- Overall Event Classification table:
  - **Top row:** Rank pill (`#1`) · Pilot name · Highest Final (`A-Final`).
  - **Bottom metrics row:** `TT Rank`, `Final Pts`, and `Best Race Lap` (preserving `.is-fastest-lap` highlight and `FL` badge).
- Header card: ensure `← Cup Standings` link and title wrap cleanly.

### 2.6 `CupStandingsView.vue` (Sticky Pilot Column + Scoped Inner Scroll)
- Add `.sticky-table-wrap` around the season standings table with `overflow-x: auto; -webkit-overflow-scrolling: touch;`.
- Add sticky left columns for `Pos` and `Pilot` (`position: sticky; left: ...; background: ...; z-index: ...`) with a crisp right divider shadow so scrolling across many rounds (`R1..R10`) never loses track of who each row belongs to.
- Ensure page body itself stays `scrollWidth <= innerWidth` even with 6+ rounds.
- Tighten cell padding on `<= 640px` (`0.48rem 0.52rem`, font-size `0.85rem`).

### 2.7 `FinalsBracketGrid.vue` (`<= 640px` Tightening)
- Minor mobile polish: keep `.bracket-pilot-row` compact with `.bracket-pilot-main` full width on top when wrapping and `.bracket-pilot-meta` left-aligned or spaced cleanly across the bottom row (`heat chips` + `TT #` + `pts`).

---

## 3. Non-Negotiable Constraints & Verification
- Keep Vue templates clean and strict ESLint compliant (`max-depth: 1`, `complexity: 8`, `max-lines-per-function: 45`, explicit return types, zero `Date.now()` outside `web/src/clock.ts`).
- Do **not** modify any Rust crates, Firebase rules, workflows, or `/overlay` files.
- Strictly `LF` (`\n`) line endings.
- All Web verification gates must pass: `npm --prefix web run lint`, `typecheck`, `test -- --run`, and `build` (plus production opt-out build check).
- Visual browser check at **`375×812`** and **`390×844`** confirming zero page-level horizontal overflow on `/`, `/cups/:cupId/races/:raceSlug`, and `/live` (active heat, Time Trials, Finals bracket, and Final Race Standings).
