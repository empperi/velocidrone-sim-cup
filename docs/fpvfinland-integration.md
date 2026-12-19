# FPV Finland Website Integration Contract

> **Scope note:** Unlike the core Sim Cup software, workflows, and [`docs/deployment.md`](./deployment.md) (which remain completely generic), this document is the dedicated cross-repository integration contract for the separate **FPV Finland** website repository consuming data from `https://simcup.fpvfinland.fi`.

---

## 1. Architecture & Base URLs

- Sim Cup runs in its own dedicated Firebase project under the FPV Finland account, completely isolated from the main `fpvfinland.fi` website.
- **Canonical web app origin:** `https://simcup.fpvfinland.fi`
- **Regional RTDB base URL format:**
  ```text
  https://<fpvfinland-simcup-project>-default-rtdb.europe-west1.firebasedatabase.app
  ```
  Replace `<fpvfinland-simcup-project>` with the actual Firebase project ID created in Step 1 of [`docs/deployment.md`](./deployment.md).
- **CORS & Auth:** Both `/live` and `/cups` are publicly readable (`.read: true` in `database.rules.json`). Firebase Realtime Database REST JSON and Server-Sent Events (SSE) endpoints respond with `Access-Control-Allow-Origin: *`, so **no Firebase SDK and no API key** are required in the `fpvfinland.fi` codebase.
- **Framing:** Firebase Hosting intentionally omits `X-Frame-Options: DENY` so future embedding options remain open if needed.

---

## 2. Public Endpoints

| Endpoint | Purpose | Recommended for `fpvfinland.fi`? |
| :--- | :--- | :---: |
| `GET <RTDB_URL>/live/meta.json` | Lightweight live event status banner (`LiveEventMeta \| null`) | **Yes** |
| `GET <RTDB_URL>/cups.json` | All published Cup seasons (`Record<cupId, { config, races? }> \| null`) | **Yes** |
| `GET <RTDB_URL>/cups/<cupId>/config.json` | Single Cup season scoring config (`CupConfig \| null`) | **Yes** |
| `GET <RTDB_URL>/cups/<cupId>/races.json` | Completed race results for a Cup (`Record<raceSlug, EventResult> \| null`) | **Yes** |
| `GET <RTDB_URL>/live.json` | Full live subtree including telemetry | **No — do not subscribe** |
| `GET <RTDB_URL>/live/active_heat.json` | High-frequency (up to 4 Hz) live heat telemetry | **No — do not subscribe** |

> **Warning:** Never subscribe the main `fpvfinland.fi` website (or homepage banners) to `/live.json` or `/live/active_heat.json`. Those paths carry the 4 Hz live telemetry firehose and will waste bandwidth and Firebase RTDB download quota for every visitor on the main site. Use `/live/meta.json` exclusively to check live status, and link users to `https://simcup.fpvfinland.fi/live` for the live stream view.

---

## 3. Exact Payload Schemas

All schemas below match the `ts-rs` generated contracts under `web/src/generated/`.

### 3.1 `GET /live/meta.json`

Source: `web/src/generated/LiveEventMeta.ts`, `web/src/generated/EventPhase.ts`.

Returns `LiveEventMeta | null`.

```ts
export type EventPhase =
  | "lobbySetup"
  | "timeTrials"
  | "bracketPreview"
  | "finalsRunning"
  | "eventCompleted";

export type LiveEventMeta = {
  /** Stable event identifier. */
  eventId: string;
  /** Human-readable event title. */
  title: string;
  /** Active track name. */
  trackName: string;
  /** Current lifecycle phase of the event. */
  phase: EventPhase;
  /** Whether a live CLI session is currently broadcasting. */
  active: boolean;
  /** Wall-clock microsecond timestamp when this subtree was produced (UnixMicros). */
  updatedAt: number;
};
```

**Empty / offline handling & heartbeat staleness:**
- `null` — No event has ever been streamed to this database yet. Treat as **offline / not live**.
- `meta.active === false` — A previous session ended cleanly (offline or event finished). Treat as **not live**.
- **60-second heartbeat guarantee:** While a live `vd-cli` session is broadcasting, it refreshes `/live/meta` every **60 seconds** with a new `updatedAt` timestamp (even during quiet periods between heats).
- **3-minute (`180_000 ms`) staleness check:** If `vd-cli` crashes or loses connectivity without marking `active: false`, `meta.active` may remain `true`. Always compare `updatedAt` (Unix microseconds) against current time before showing a live indicator:

  ```ts
  const LIVE_STALE_TIMEOUT_MS = 180_000;
  const isLive =
    meta?.active === true && Date.now() - meta.updatedAt / 1000 <= LIVE_STALE_TIMEOUT_MS;
  ```

- When `isLive` is `true`, show a live indicator linking to `https://simcup.fpvfinland.fi/live`.

### 3.2 `GET /cups.json`

Returns `Record<string, { config: CupConfig; races?: Record<string, EventResult> }> | null`.

### 3.3 `GET /cups/<cupId>/config.json`

Source: `web/src/generated/CupConfig.ts`.

Returns `CupConfig | null`.

```ts
export type CupConfig = {
  /** Stable slug/identifier for the Cup season (e.g. "2027-winter"). */
  cupId: string;
  /** Human-readable Cup title. */
  title: string;
  /** Championship points awarded by overall event rank (0-indexed: index 0 is 1st overall). */
  pointsByOverallRank: Array<number>;
  /** Minimum points awarded to every ranked event participant outside the explicit table. */
  participationPoints: number;
  /** Number of lowest-scoring races dropped per pilot when computing season totals. */
  dropWorstNRaces: number;
  /** Bonus Cup points awarded to the overall Time Trial #1 qualifier. */
  timeTrialFirstBonus: number;
  /** Optional map of alias keys (case-insensitive pilot name or "uid:<id>") to canonical display names. */
  pilotAliases?: { [key in string]?: string };
};
```

RTDB validation (`database.rules.json`) requires `cupId`, `title`, `participationPoints`, `dropWorstNRaces`, and `timeTrialFirstBonus` to exist with the expected primitive types. Treat `pilotAliases` as optional (default `{}` when omitted or `null`); when present, `"uid:<id>"` entries take precedence over case-insensitive trimmed pilot name keys.

### 3.4 `GET /cups/<cupId>/races.json`

Returns `Record<string, EventResult> | null`, keyed by `<raceSlug>`.

Source: `web/src/generated/EventResult.ts`, `EventConfig.ts`, `FinalsConfig.ts`, `TimeTrialEntry.ts`, `TimeTrialMetric.ts`, `FinalBracketNode.ts`, `FinalPilotStanding.ts`, `PilotHeatResult.ts`, `OverallStanding.ts`.

```ts
export type FinalsConfig = {
  /** Target number of pilots per Final (4..=6, default 4). */
  targetGroupSize: number;
  /** Number of heats run in each Final (1..=5, default 5). */
  heatsPerFinal: number;
  /** Points awarded by finishing position (0-indexed: index 0 is 1st place). */
  pointsTable: Array<number>;
  /** Whether ties in total Final points break by time_trial_rank ascending. */
  tieBreakByTimeTrialRank: boolean;
};

export type EventConfig = {
  /** Stable slug/identifier for the event (e.g. "01-opening-round"). */
  eventId: string;
  /** Human-readable event title. */
  title: string;
  /** Track name for the event. */
  trackName: string;
  /** Bump-up Finals configuration for this event. */
  finals: FinalsConfig;
};

export type TimeTrialMetric =
  | { kind: "threeConsecutive"; totalMs: number }
  | { kind: "twoConsecutive"; totalMs: number }
  | { kind: "singleLap"; bestLapMs: number }
  | { kind: "furthestGate"; lap: number; gate: number; timeMs: number };

export type TimeTrialEntry = {
  /** Strict 1-based qualifying rank. */
  rank: number;
  /** Pilot display name from Velocidrone telemetry. */
  pilotName: string;
  /** Numeric Velocidrone pilot user ID, if known (PilotUid). */
  uid: number | null;
  /** Best qualifying tier metric achieved. */
  metric: TimeTrialMetric;
  /** Fastest individual lap recorded across Time Trials, if any (RaceTimeMs). */
  bestLapMs: number | null;
  /** Number of Time Trial heats the pilot participated in. */
  runsCount: number;
  /** Elapsed session microsecond timestamp when metric was achieved (ElapsedMicros). */
  achievedAt: number;
};

export type PilotHeatResult = {
  /** 1-based heat number within the Final. */
  heatNumber: number;
  /** Finishing position (1-based) in the heat, or null if DNS. */
  position: number | null;
  /** Points earned for this heat. */
  points: number;
  /** Total heat time in milliseconds if the pilot completed all laps (RaceTimeMs). */
  totalTimeMs: number | null;
  /** Completed laps recorded in this heat. */
  lapsCompleted: number;
  /** Furthest gate reached on the last recorded lap. */
  gateReached: number;
  /** Whether the pilot crossed the finish line normally. */
  finished: boolean;
  /** Whether the pilot did not start (DNS) in an accepted heat. */
  dns: boolean;
  /** Fastest single completed lap recorded during this Finals heat, if any (RaceTimeMs). */
  bestLapMs: number | null;
  /** Optional disqualification flag (defaults to false when omitted in legacy records; 0 points). */
  dq?: boolean;
  /** Optional Race Director note explaining a manual heat result override (defaults to null). */
  adjustmentNote?: string | null;
};

export type FinalSlotOrigin = 'directSeed' | 'bumpUp';

export type FinalPilotStanding = {
  /** Pilot display name. */
  pilotName: string;
  /** Numeric Velocidrone pilot user ID, if known (PilotUid). */
  uid: number | null;
  /** Strict Time Trial rank used for seeding and Final tie-breaking. */
  timeTrialRank: number;
  /** Whether this pilot was directly seeded or bumped up from a lower Final. */
  origin: FinalSlotOrigin;
  /** Per-heat results recorded so far in this Final. */
  heatResults: Array<PilotHeatResult>;
  /** Cumulative points across completed heats in this Final. */
  totalPoints: number;
  /** Current 1-based standing inside this Final. */
  rankInFinal: number;
  /** Whether this pilot advances (bumps up) to the next higher Final. */
  advanced: boolean;
};

export type FinalBracketNode = {
  /** Zero-based Final index (0 = A-Final, 1 = B-Final, ...) (FinalIndex). */
  finalIndex: number;
  /** Display label (e.g. "A-Final"). */
  label: string;
  /** Total heats scheduled for this Final. */
  heatsTotal: number;
  /** Number of heats completed and accepted so far. */
  heatsCompleted: number;
  /** Number of top finishers who bump up (0 for A-Final). */
  advanceCount: number;
  /** Current standings of pilots assigned to this Final. */
  standings: Array<FinalPilotStanding>;
  /** Whether all heats in this Final are complete and locked. */
  completed: boolean;
};

export type OverallStanding = {
  /** Final 1-based event rank. */
  overallRank: number;
  /** Pilot display name. */
  pilotName: string;
  /** Numeric Velocidrone pilot user ID, if known (PilotUid). */
  uid: number | null;
  /** Qualifying Time Trial rank. */
  timeTrialRank: number;
  /** Highest Final reached by the pilot (FinalIndex). */
  finalReached: number;
  /** Total points scored in finalReached. */
  finalPoints: number;
  /** Fastest single lap achieved across all Finals race heats flown by this pilot, if any (RaceTimeMs). */
  bestRaceLapMs: number | null;
};

export type EventResult = {
  /** Schema version for forward-compatible Cup aggregation (currently 1). */
  schemaVersion: number;
  /** Event configuration snapshot. */
  event: EventConfig;
  /** Wall-clock microsecond timestamp when the event was finalized (UnixMicros). */
  completedAt: number;
  /** Final Time Trial leaderboard. */
  timeTrials: Array<TimeTrialEntry>;
  /** Completed Finals bracket nodes. */
  finals: Array<FinalBracketNode>;
  /** Final overall event classification (1..=P). */
  overallStandings: Array<OverallStanding>;
};
```

RTDB validation (`database.rules.json`) enforces `schemaVersion === 1`, numeric `completedAt`, and `event` containing `eventId`, `title`, `trackName`, and `finals`.

---

## 4. Critical RTDB Normalization Caveats

Firebase Realtime Database does not preserve empty arrays and may serialize sparse or updated arrays as numeric-keyed JSON objects:

1. **Omitted empty arrays:** RTDB drops properties whose value is `[]` or `null`. Always treat array fields as potentially `undefined` or `null`:
   - `CupConfig.pointsByOverallRank`
   - `FinalsConfig.pointsTable`
   - `EventResult.timeTrials`
   - `EventResult.finals`
   - `EventResult.overallStandings`
   - `FinalBracketNode.standings`
   - `FinalPilotStanding.heatResults`
2. **Numeric-keyed object maps:** Instead of `[a, b]`, RTDB may return `{"0": a, "1": b}` (or sparse keys like `{"0": a, "2": b}`).

Normalize every array field before iterating:

```ts
export function normalizeRtdbArray<T>(value: unknown): T[] {
  if (Array.isArray(value)) {
    return value.filter((item): item is T => item !== null && item !== undefined);
  }
  if (typeof value !== "object" || value === null) {
    return [];
  }
  return Object.entries(value as Record<string, T>)
    .sort(([a], [b]) => Number(a) - Number(b))
    .map(([, item]) => item)
    .filter((item): item is T => item !== null && item !== undefined);
}
```

---

## 5. `fetch()` vs `EventSource` (SSE) Recommendations

- **Default: plain `fetch()`**
  - Best for SSR/SSG builds, navigation headers, event list cards, and periodic polling (for example, every 30–60 seconds on a status badge).
  - Minimal connection overhead and easy to cache at the framework/CDN layer.
- **Optional: lightweight `EventSource` SSE on `/live/meta.json` only**
  - Use `new EventSource(`${RTDB_URL}/live/meta.json`)` only on a dedicated live banner/page if you want instant transitions between offline and live without polling.
  - Firebase RTDB emits `put` and `patch` named events (`eventSource.addEventListener("put", ...)`), where `JSON.parse(event.data)` has `{ path, data }`.
  - Always close the `EventSource` on unmount/cleanup, and **never** point it at `/live.json` or `/live/active_heat.json`.

---

## 6. Canonical Deep Links

| Destination | URL |
| :--- | :--- |
| Cup standings home | `https://simcup.fpvfinland.fi/` |
| Live race dashboard | `https://simcup.fpvfinland.fi/live` |
| Completed race results | `https://simcup.fpvfinland.fi/cups/<cupId>/races/<raceSlug>` |

---

## 7. Zero-Dependency Live Status Example

```ts
export interface LiveMeta {
  eventId: string;
  title: string;
  trackName: string;
  phase:
    | "lobbySetup"
    | "timeTrials"
    | "bracketPreview"
    | "finalsRunning"
    | "eventCompleted";
  active: boolean;
  updatedAt: number;
}

const SIMCUP_RTDB_URL =
  "https://<fpvfinland-simcup-project>-default-rtdb.europe-west1.firebasedatabase.app";

export async function fetchLiveSimCupStatus(): Promise<{
  isLive: boolean;
  meta: LiveMeta | null;
  liveUrl: string;
}> {
  const response = await fetch(`${SIMCUP_RTDB_URL}/live/meta.json`, {
    cache: "no-store",
  });
  if (!response.ok) {
    return { isLive: false, meta: null, liveUrl: "https://simcup.fpvfinland.fi/live" };
  }
  const meta = (await response.json()) as LiveMeta | null;
  const LIVE_STALE_TIMEOUT_MS = 180_000;
  const isLive =
    meta?.active === true && Date.now() - meta.updatedAt / 1000 <= LIVE_STALE_TIMEOUT_MS;
  return { isLive, meta, liveUrl: "https://simcup.fpvfinland.fi/live" };
}
```
