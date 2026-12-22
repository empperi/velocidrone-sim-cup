import { SystemClock, type Clock, type UnixMicros } from '../clock';
import { parseRtdbSseEvent } from './rtdbNormalize';

/**
 * Default inactivity watchdog timeout in ms (1.5× Firebase RTDB's ~30s `keep-alive` interval).
 */
export const DEFAULT_SSE_STALL_TIMEOUT_MS = 45_000;

/**
 * Default initial reconnect backoff delay in ms after an SSE disconnect or stall.
 */
export const DEFAULT_SSE_BASE_RETRY_MS = 1_000;

/**
 * Default maximum reconnect backoff delay cap in ms.
 */
export const DEFAULT_SSE_MAX_RETRY_MS = 15_000;

const EVENT_SOURCE_CLOSED = 2;

/**
 * Minimal browser `EventSource` surface required by RTDB SSE adapters.
 */
export interface EventSourceLike {
  readonly readyState?: number | undefined;
  addEventListener(type: string, listener: (event: Event) => void): void;
  close(): void;
}

/**
 * Minimal event target surface for browser `online` connectivity wake-up signals.
 */
export interface OnlineEventTargetLike {
  addEventListener(type: string, listener: () => void): void;
  removeEventListener?(type: string, listener: () => void): void;
}

/**
 * Minimal document surface for tab `visibilitychange` wake-up signals.
 */
export interface VisibilityEventTargetLike {
  readonly visibilityState: string;
  addEventListener(type: string, listener: () => void): void;
  removeEventListener?(type: string, listener: () => void): void;
}

/**
 * Shared resilient SSE transport options for Firebase RTDB adapters.
 */
export interface RtdbSseTransportOptions {
  readonly createEventSource?: ((url: string) => EventSourceLike) | undefined;
  readonly clock?: Clock | undefined;
  readonly stallTimeoutMs?: number | undefined;
  readonly baseRetryMs?: number | undefined;
  readonly maxRetryMs?: number | undefined;
  readonly windowTarget?: OnlineEventTargetLike | null | undefined;
  readonly documentTarget?: VisibilityEventTargetLike | null | undefined;
}

/**
 * Configuration options for {@link subscribeRtdbSseStream}.
 */
export interface SubscribeRtdbSseStreamOptions extends RtdbSseTransportOptions {
  readonly url: string;
  readonly onData: (path: string, data: unknown, isPut: boolean) => void;
  readonly onConnectionChange: (connected: boolean) => void;
}

/**
 * Computes the capped exponential reconnect delay in milliseconds (`1s -> 2s -> 4s -> 8s -> 15s`).
 */
export function computeSseReconnectDelayMs(
  attempt: number,
  baseMs: number = DEFAULT_SSE_BASE_RETRY_MS,
  maxMs: number = DEFAULT_SSE_MAX_RETRY_MS,
): number {
  const safeAttempt = Math.max(0, Math.floor(Number.isFinite(attempt) ? attempt : 0));
  const safeBase = Math.max(0, Number.isFinite(baseMs) ? baseMs : DEFAULT_SSE_BASE_RETRY_MS);
  const safeMax = Math.max(safeBase, Number.isFinite(maxMs) ? maxMs : DEFAULT_SSE_MAX_RETRY_MS);
  return Math.min(safeMax, safeBase * 2 ** safeAttempt);
}

interface ResolvedStreamConfig {
  readonly url: string;
  readonly createEventSource: (url: string) => EventSourceLike;
  readonly clock: Clock;
  readonly stallTimeoutMs: number;
  readonly baseRetryMs: number;
  readonly maxRetryMs: number;
  readonly windowTarget: OnlineEventTargetLike | null;
  readonly documentTarget: VisibilityEventTargetLike | null;
  readonly onData: (path: string, data: unknown, isPut: boolean) => void;
  readonly onConnectionChange: (connected: boolean) => void;
}

function defaultWindowTarget(): OnlineEventTargetLike | null {
  return typeof window === 'undefined' ? null : window;
}

function defaultDocumentTarget(): VisibilityEventTargetLike | null {
  return typeof document === 'undefined' ? null : document;
}

function resolveStreamConfig(options: SubscribeRtdbSseStreamOptions): ResolvedStreamConfig {
  return {
    url: options.url,
    createEventSource: options.createEventSource ?? ((url) => new EventSource(url)),
    clock: options.clock ?? new SystemClock(),
    stallTimeoutMs: options.stallTimeoutMs ?? DEFAULT_SSE_STALL_TIMEOUT_MS,
    baseRetryMs: options.baseRetryMs ?? DEFAULT_SSE_BASE_RETRY_MS,
    maxRetryMs: options.maxRetryMs ?? DEFAULT_SSE_MAX_RETRY_MS,
    windowTarget: options.windowTarget !== undefined ? options.windowTarget : defaultWindowTarget(),
    documentTarget:
      options.documentTarget !== undefined ? options.documentTarget : defaultDocumentTarget(),
    onData: options.onData,
    onConnectionChange: options.onConnectionChange,
  };
}

interface SourceEventHandlers {
  readonly isActive: () => boolean;
  readonly onOpen: () => void;
  readonly onKeepAlive: () => void;
  readonly onPayload: (event: Event, isPut: boolean) => void;
  readonly onTerminate: () => void;
}

function attachSourceListeners(source: EventSourceLike, handlers: SourceEventHandlers): void {
  const guard = (fn: (event: Event) => void) => (event: Event): void => {
    if (handlers.isActive()) {
      fn(event);
    }
  };
  source.addEventListener('open', guard(() => handlers.onOpen()));
  source.addEventListener('keep-alive', guard(() => handlers.onKeepAlive()));
  source.addEventListener('put', guard((event) => handlers.onPayload(event, true)));
  source.addEventListener('patch', guard((event) => handlers.onPayload(event, false)));
  source.addEventListener('cancel', guard(() => handlers.onTerminate()));
  source.addEventListener('auth_revoked', guard(() => handlers.onTerminate()));
  source.addEventListener('error', guard(() => handlers.onTerminate()));
}

function attachWakeUpListeners(
  windowTarget: OnlineEventTargetLike | null,
  documentTarget: VisibilityEventTargetLike | null,
  onOnline: () => void,
  onVisible: () => void,
): () => void {
  const handleVisibility = (): void => {
    if (documentTarget?.visibilityState === 'visible') {
      onVisible();
    }
  };
  windowTarget?.addEventListener('online', onOnline);
  documentTarget?.addEventListener('visibilitychange', handleVisibility);
  return (): void => {
    windowTarget?.removeEventListener?.('online', onOnline);
    documentTarget?.removeEventListener?.('visibilitychange', handleVisibility);
  };
}

function isElapsedBeyondStall(
  now: UnixMicros,
  lastActivityAt: UnixMicros,
  stallTimeoutMs: number,
): boolean {
  return (
    Number.isFinite(stallTimeoutMs) &&
    stallTimeoutMs > 0 &&
    now - lastActivityAt > stallTimeoutMs * 1000
  );
}

class RtdbSseController {
  private readonly config: ResolvedStreamConfig;
  private readonly detachWakeUp: () => void;
  private disposed = false;
  private connected = false;
  private attempt = 0;
  private lastActivityAt: UnixMicros;
  private activeSource: EventSourceLike | null = null;
  private stallTimer: ReturnType<typeof setTimeout> | null = null;
  private retryTimer: ReturnType<typeof setTimeout> | null = null;

  public constructor(config: ResolvedStreamConfig) {
    this.config = config;
    this.lastActivityAt = config.clock.now();
    this.detachWakeUp = attachWakeUpListeners(
      config.windowTarget,
      config.documentTarget,
      () => this.reconnectNow(),
      () => this.handleVisible(),
    );
    this.openAttempt();
  }

  public dispose(): void {
    if (this.disposed) {
      return;
    }
    this.disposed = true;
    this.clearStallTimer();
    this.clearRetryTimer();
    this.detachWakeUp();
    this.closeActiveSource();
  }

  private clearStallTimer(): void {
    if (this.stallTimer !== null) {
      clearTimeout(this.stallTimer);
      this.stallTimer = null;
    }
  }

  private clearRetryTimer(): void {
    if (this.retryTimer !== null) {
      clearTimeout(this.retryTimer);
      this.retryTimer = null;
    }
  }

  private closeActiveSource(): void {
    const current = this.activeSource;
    this.activeSource = null;
    if (current !== null) {
      current.close();
    }
  }

  private needsWakeReconnect(): boolean {
    if (!this.connected || this.retryTimer !== null || this.activeSource === null) {
      return true;
    }
    if (this.activeSource.readyState === EVENT_SOURCE_CLOSED) {
      return true;
    }
    return isElapsedBeyondStall(
      this.config.clock.now(),
      this.lastActivityAt,
      this.config.stallTimeoutMs,
    );
  }

  private handleVisible(): void {
    if (this.needsWakeReconnect()) {
      this.reconnectNow();
    }
  }

  private reconnectNow(): void {
    if (this.disposed) {
      return;
    }
    this.clearStallTimer();
    this.clearRetryTimer();
    this.closeActiveSource();
    const wasConnected = this.connected;
    this.connected = false;
    this.attempt = 0;
    if (wasConnected) {
      this.config.onConnectionChange(false);
    }
    this.openAttempt();
  }

  private scheduleReconnect(): void {
    if (this.disposed || this.retryTimer !== null) {
      return;
    }
    const delayMs = computeSseReconnectDelayMs(
      this.attempt,
      this.config.baseRetryMs,
      this.config.maxRetryMs,
    );
    this.attempt += 1;
    this.retryTimer = setTimeout(() => {
      this.retryTimer = null;
      this.openAttempt();
    }, delayMs);
  }

  private disconnect(source: EventSourceLike | null): void {
    if (this.disposed || source === null || source !== this.activeSource) {
      return;
    }
    this.clearStallTimer();
    this.closeActiveSource();
    this.connected = false;
    this.config.onConnectionChange(false);
    this.scheduleReconnect();
  }

  private resetWatchdog(): void {
    this.lastActivityAt = this.config.clock.now();
    this.clearStallTimer();
    const timeoutMs = this.config.stallTimeoutMs;
    if (this.disposed || !Number.isFinite(timeoutMs) || timeoutMs <= 0) {
      return;
    }
    const expectedSource = this.activeSource;
    this.stallTimer = setTimeout(() => {
      this.disconnect(expectedSource);
    }, timeoutMs);
  }

  private handlePayload(event: Event, isPut: boolean): void {
    this.resetWatchdog();
    const parsed = parseRtdbSseEvent(event);
    if (parsed !== null) {
      this.config.onData(parsed.path, parsed.data, isPut);
    }
  }

  private openAttempt(): void {
    if (this.disposed) {
      return;
    }
    this.clearRetryTimer();
    this.clearStallTimer();
    this.closeActiveSource();
    const source = this.config.createEventSource(this.config.url);
    this.activeSource = source;
    this.resetWatchdog();
    attachSourceListeners(source, {
      isActive: () => !this.disposed && source === this.activeSource,
      onOpen: () => {
        this.attempt = 0;
        this.connected = true;
        this.resetWatchdog();
        this.config.onConnectionChange(true);
      },
      onKeepAlive: () => this.resetWatchdog(),
      onPayload: (event, isPut) => this.handlePayload(event, isPut),
      onTerminate: () => this.disconnect(source),
    });
  }
}

/**
 * Opens a resilient Firebase RTDB Server-Sent Events stream with `keep-alive` stall detection,
 * capped exponential backoff, wake-up recovery, and an idempotent `unsubscribe` callback.
 */
export function subscribeRtdbSseStream(options: SubscribeRtdbSseStreamOptions): () => void {
  const controller = new RtdbSseController(resolveStreamConfig(options));
  return (): void => controller.dispose();
}
