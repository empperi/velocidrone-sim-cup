import { FirebaseRtdbAdapter } from '../adapters/firebaseRtdbAdapter';
import { LocalWebSocketAdapter } from '../adapters/localWsAdapter';
import type { RaceFeedAdapter, RaceFeedCallbacks } from '../adapters/types';
import type { LiveConnectionStatus } from '../composables/useLiveRaceFeed';
import type { EventPhase } from '../generated/EventPhase';
import type { FinalBracketNode } from '../generated/FinalBracketNode';
import type { LiveActiveHeat } from '../generated/LiveActiveHeat';
import type { LiveBracketState } from '../generated/LiveBracketState';
import type { LiveEventMeta } from '../generated/LiveEventMeta';
import {
  formatFinalLabel,
  resolveActiveFinalIndex,
  sortBracketNodes,
} from '../viewHelpers';
import {
  DEMO_ACTIVE_HEAT,
  DEMO_BRACKET_STATE,
  DEMO_COUNTDOWN_HEAT,
  DEMO_EVENT_META,
  DEMO_TT_META,
} from './overlayDemoData';

/**
 * Explicit scene override selected via `?scene=auto|hud|bracket|tt`.
 */
export type OverlayScene = 'auto' | 'hud' | 'bracket' | 'tt';

/**
 * Horizontal screen edge anchor for floating overlay cards.
 */
export type OverlayAnchor = 'left' | 'right';

/**
 * Resolved broadcast component mode rendered by `OverlayView`.
 */
export type OverlayDisplayMode =
  | 'hidden'
  | 'countdown'
  | 'heat-tower'
  | 'final-card'
  | 'tt-card'
  | 'bracket-full';

/**
 * Supported deterministic demo fixture presets for `?demo=...`.
 */
export type OverlayDemoMode = false | 'heat' | 'countdown' | 'tt' | 'finals';

/**
 * Parsed and clamped OBS overlay layout/query options.
 */
export interface OverlayOptions {
  readonly scene: OverlayScene;
  readonly anchor: OverlayAnchor;
  readonly scale: number;
  readonly checkerBg: boolean;
  readonly demo: OverlayDemoMode;
}

/**
 * Minimal browser location fields required to derive host-matched WebSocket URLs.
 */
export interface OverlayLocationLike {
  readonly host: string;
  readonly hostname: string;
  readonly protocol: string;
}

/**
 * Resolved transport target describing which live adapter {@link selectOverlayAdapter} builds.
 */
export type OverlayTransportTarget =
  | { readonly kind: 'demo'; readonly mode: Exclude<OverlayDemoMode, false> }
  | { readonly kind: 'ws'; readonly url: string }
  | { readonly kind: 'rtdb'; readonly rtdbUrl: string };

const MIN_SCALE = 0.5;
const MAX_SCALE = 2.0;

function nonEmpty(value: string | null | undefined): string | null {
  if (value === null || value === undefined || value.trim().length === 0) {
    return null;
  }
  return value.trim();
}

function parseScene(raw: string | null): OverlayScene {
  if (raw === 'hud' || raw === 'bracket' || raw === 'tt') {
    return raw;
  }
  return 'auto';
}

function parseAnchor(raw: string | null): OverlayAnchor {
  return raw === 'right' ? 'right' : 'left';
}

function parseScale(raw: string | null): number {
  const trimmed = nonEmpty(raw);
  if (trimmed === null) {
    return 1;
  }
  const parsed = Number(trimmed);
  if (!Number.isFinite(parsed)) {
    return 1;
  }
  return Math.min(MAX_SCALE, Math.max(MIN_SCALE, parsed));
}

function parseDemoMode(raw: string | null): OverlayDemoMode {
  if (raw === '1' || raw === 'true' || raw === 'heat') {
    return 'heat';
  }
  if (raw === 'countdown' || raw === 'tt' || raw === 'finals') {
    return raw;
  }
  return false;
}

/**
 * Parses URL search parameters into validated, clamped {@link OverlayOptions}.
 */
export function parseOverlayOptions(search: string): OverlayOptions {
  const params = new URLSearchParams(search);
  return {
    scene: parseScene(params.get('scene')),
    anchor: parseAnchor(params.get('anchor')),
    scale: parseScale(params.get('scale')),
    checkerBg: params.get('bg') === 'checker',
    demo: parseDemoMode(params.get('demo')),
  };
}

function isCountdownActive(activeHeat: LiveActiveHeat | null): boolean {
  return (
    activeHeat !== null &&
    !activeHeat.raceActive &&
    activeHeat.countdown !== null &&
    activeHeat.countdown > 0 &&
    activeHeat.pilots.length === 0
  );
}

function hasActiveHeatDisplay(activeHeat: LiveActiveHeat | null): boolean {
  if (activeHeat === null) {
    return false;
  }
  return activeHeat.raceActive || activeHeat.countdown !== null || activeHeat.pilots.length > 0;
}

function isFinalsPhase(phase: EventPhase | null): boolean {
  return phase === 'bracketPreview' || phase === 'finalsRunning' || phase === 'eventCompleted';
}

function hasFinals(bracket: LiveBracketState | null): boolean {
  return bracket !== null && bracket.finals.length > 0;
}

function hasTimeTrials(bracket: LiveBracketState | null): boolean {
  return bracket !== null && bracket.timeTrials.length > 0;
}

function resolvePhase(meta: LiveEventMeta | null, activeHeat: LiveActiveHeat | null): EventPhase | null {
  if (meta !== null) {
    return meta.phase;
  }
  return activeHeat !== null ? activeHeat.phase : null;
}

function resolveHudMode(activeHeat: LiveActiveHeat | null): OverlayDisplayMode {
  if (isCountdownActive(activeHeat)) {
    return 'countdown';
  }
  return hasActiveHeatDisplay(activeHeat) ? 'heat-tower' : 'hidden';
}

function resolveAutoMode(
  phase: EventPhase | null,
  bracket: LiveBracketState | null,
  activeHeat: LiveActiveHeat | null,
): OverlayDisplayMode {
  if (isCountdownActive(activeHeat)) {
    return 'countdown';
  }
  if (hasActiveHeatDisplay(activeHeat)) {
    return 'heat-tower';
  }
  if (isFinalsPhase(phase)) {
    return hasFinals(bracket) ? 'bracket-full' : 'hidden';
  }
  if (phase === 'timeTrials') {
    return hasTimeTrials(bracket) ? 'tt-card' : 'hidden';
  }
  return 'hidden';
}

/**
 * Resolves the active {@link OverlayDisplayMode} from query options, connection status, and live telemetry.
 */
export function resolveOverlayMode(
  options: OverlayOptions,
  status: LiveConnectionStatus,
  meta: LiveEventMeta | null,
  bracket: LiveBracketState | null,
  activeHeat: LiveActiveHeat | null,
): OverlayDisplayMode {
  if (options.demo === false && status !== 'live') {
    return 'hidden';
  }
  if (options.scene === 'hud') {
    return resolveHudMode(activeHeat);
  }
  if (options.scene === 'bracket') {
    return hasFinals(bracket) ? 'bracket-full' : 'hidden';
  }
  if (options.scene === 'tt') {
    return hasTimeTrials(bracket) ? 'tt-card' : 'hidden';
  }
  return resolveAutoMode(resolvePhase(meta, activeHeat), bracket, activeHeat);
}

function resolveDemoActiveHeat(mode: Exclude<OverlayDemoMode, false>): LiveActiveHeat | null {
  if (mode === 'heat') {
    return DEMO_ACTIVE_HEAT;
  }
  if (mode === 'countdown') {
    return DEMO_COUNTDOWN_HEAT;
  }
  return null;
}

/**
 * Deterministic {@link RaceFeedAdapter} emitting static broadcast fixtures immediately for `?demo=...`.
 */
export class DemoOverlayAdapter implements RaceFeedAdapter {
  private readonly mode: Exclude<OverlayDemoMode, false>;

  public constructor(mode: Exclude<OverlayDemoMode, false> = 'heat') {
    this.mode = mode;
  }

  /**
   * Emits demo `meta`, `bracket`, `activeHeat`, and connected status synchronously.
   */
  public subscribe(callbacks: RaceFeedCallbacks): () => void {
    callbacks.onConnectionChange(true);
    callbacks.onMeta(this.mode === 'tt' ? DEMO_TT_META : DEMO_EVENT_META);
    callbacks.onBracket(DEMO_BRACKET_STATE);
    callbacks.onActiveHeat(resolveDemoActiveHeat(this.mode));
    return (): void => undefined;
  }
}

function resolveDefaultWsTarget(location: OverlayLocationLike): OverlayTransportTarget {
  const wsProto = location.protocol === 'https:' ? 'wss:' : 'ws:';
  const host = nonEmpty(location.host) ?? '127.0.0.1:9000';
  return { kind: 'ws', url: `${wsProto}//${host}/ws` };
}

/**
 * Resolves the pure {@link OverlayTransportTarget} from URL parameters, page location, and RTDB env config.
 */
export function resolveOverlayTransport(
  search: string,
  location: OverlayLocationLike,
  envRtdbUrl?: string,
): OverlayTransportTarget {
  const demoMode = parseOverlayOptions(search).demo;
  if (demoMode !== false) {
    return { kind: 'demo', mode: demoMode };
  }
  const params = new URLSearchParams(search);
  const wsUrl = nonEmpty(params.get('ws'));
  if (wsUrl !== null) {
    return { kind: 'ws', url: wsUrl };
  }
  if (params.get('source') === 'local') {
    const hostname = nonEmpty(location.hostname) ?? '127.0.0.1';
    return { kind: 'ws', url: `ws://${hostname}:9000/ws` };
  }
  const rtdbUrl = nonEmpty(params.get('rtdb')) ?? nonEmpty(envRtdbUrl);
  if (rtdbUrl !== null) {
    return { kind: 'rtdb', rtdbUrl };
  }
  return resolveDefaultWsTarget(location);
}

/**
 * Selects and instantiates the {@link RaceFeedAdapter} for the OBS overlay route.
 */
export function selectOverlayAdapter(
  search: string,
  location: OverlayLocationLike,
  envRtdbUrl?: string,
): RaceFeedAdapter {
  const target = resolveOverlayTransport(search, location, envRtdbUrl);
  switch (target.kind) {
    case 'demo':
      return new DemoOverlayAdapter(target.mode);
    case 'ws':
      return new LocalWebSocketAdapter({ url: target.url });
    case 'rtdb':
      return new FirebaseRtdbAdapter({ rtdbUrl: target.rtdbUrl });
  }
}

function findFinalByIndex(
  finals: readonly FinalBracketNode[],
  finalIndex: number | null,
): FinalBracketNode | null {
  if (finalIndex === null) {
    return null;
  }
  return finals.find((node) => node.finalIndex === finalIndex) ?? null;
}

/**
 * Resolves the relevant {@link FinalBracketNode} for heat headers and intermission cards.
 */
export function resolveOverlayFinalNode(
  activeHeat: LiveActiveHeat | null,
  finals: readonly FinalBracketNode[],
  phase: EventPhase | null,
): FinalBracketNode | null {
  if (finals.length === 0) {
    return null;
  }
  const activeIdx = resolveActiveFinalIndex(activeHeat, finals, phase);
  const byActive = findFinalByIndex(finals, activeIdx);
  if (byActive !== null) {
    return byActive;
  }
  const byHeat = findFinalByIndex(finals, activeHeat !== null ? activeHeat.finalIndex : null);
  return byHeat ?? sortBracketNodes(finals).at(-1) ?? null;
}

/**
 * Formats the centered pre-race countdown value (`5..1` or `GO!` at `0`).
 */
export function formatCountdownLabel(countdown: number): string {
  return countdown <= 0 ? 'GO!' : String(countdown);
}

/**
 * Formats the compact heat header pill (e.g. `B-Final · Heat 2/2` or `Time Trials · Heat 1`).
 */
export function formatTowerHeatBadge(
  heat: LiveActiveHeat,
  activeFinal: FinalBracketNode | null,
): string {
  const label = formatFinalLabel(heat.finalIndex);
  if (heat.finalIndex !== null && activeFinal !== null && activeFinal.heatsTotal > 0) {
    return `${label} · Heat ${heat.heatNumber}/${activeFinal.heatsTotal}`;
  }
  return `${label} · Heat ${heat.heatNumber}`;
}

/**
 * Computes percentage completion (`0..100`) for a Final's heats progress bar.
 */
export function formatHeatProgressPct(node: FinalBracketNode): number {
  if (node.heatsTotal <= 0) {
    return 0;
  }
  return Math.min(100, Math.round((node.heatsCompleted / node.heatsTotal) * 100));
}
