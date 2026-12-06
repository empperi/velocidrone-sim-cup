import { parseLiveFeedMessage } from './parsers';
import type { LiveFeedMessage, RaceFeedAdapter, RaceFeedCallbacks } from './types';

/**
 * Minimal browser WebSocket surface required by {@link LocalWebSocketAdapter}.
 */
export interface WebSocketLike {
  addEventListener(type: string, listener: (event: Event) => void): void;
  close(): void;
}

/**
 * Configuration options for {@link LocalWebSocketAdapter}.
 */
export interface LocalWebSocketAdapterOptions {
  readonly url: string;
  readonly reconnectDelayMs?: number;
  readonly createWebSocket?: (url: string) => WebSocketLike;
}

function dispatchMessage(message: LiveFeedMessage, callbacks: RaceFeedCallbacks): void {
  switch (message.kind) {
    case 'meta':
      callbacks.onMeta(message.payload);
      return;
    case 'bracket':
      callbacks.onBracket(message.payload);
      return;
    case 'activeHeat':
      callbacks.onActiveHeat(message.payload);
      return;
  }
}

function handleIncomingEvent(event: Event, callbacks: RaceFeedCallbacks): void {
  if (!(event instanceof MessageEvent) || typeof event.data !== 'string') {
    return;
  }
  const message = parseLiveFeedMessage(event.data);
  if (message !== null) {
    dispatchMessage(message, callbacks);
  }
}

function attachSocketListeners(
  socket: WebSocketLike,
  callbacks: RaceFeedCallbacks,
  onClosed: () => void,
): void {
  socket.addEventListener('open', () => {
    callbacks.onConnectionChange(true);
  });
  socket.addEventListener('message', (event) => {
    handleIncomingEvent(event, callbacks);
  });
  socket.addEventListener('close', () => {
    callbacks.onConnectionChange(false);
    onClosed();
  });
  socket.addEventListener('error', () => {
    callbacks.onConnectionChange(false);
  });
}

/**
 * {@link RaceFeedAdapter} connecting to the local CLI WebSocket server with auto-reconnect.
 */
export class LocalWebSocketAdapter implements RaceFeedAdapter {
  private readonly url: string;
  private readonly reconnectDelayMs: number;
  private readonly createWebSocket: (url: string) => WebSocketLike;

  /**
   * Creates a WebSocket feed adapter targeting `options.url`.
   */
  public constructor(options: LocalWebSocketAdapterOptions) {
    this.url = options.url;
    this.reconnectDelayMs = options.reconnectDelayMs ?? 1500;
    this.createWebSocket = options.createWebSocket ?? ((target) => new WebSocket(target));
  }

  /**
   * Opens the WebSocket connection and automatically reconnects until unsubscribed.
   */
  public subscribe(callbacks: RaceFeedCallbacks): () => void {
    let disposed = false;
    let activeSocket: WebSocketLike | null = null;
    let reconnectTimer: ReturnType<typeof setTimeout> | null = null;

    const scheduleReconnect = (): void => {
      if (disposed || reconnectTimer !== null) {
        return;
      }
      reconnectTimer = setTimeout(() => {
        reconnectTimer = null;
        connect();
      }, this.reconnectDelayMs);
    };

    const connect = (): void => {
      if (disposed) {
        return;
      }
      const socket = this.createWebSocket(this.url);
      activeSocket = socket;
      attachSocketListeners(socket, callbacks, scheduleReconnect);
    };

    connect();

    return (): void => {
      disposed = true;
      if (reconnectTimer !== null) {
        clearTimeout(reconnectTimer);
        reconnectTimer = null;
      }
      activeSocket?.close();
      activeSocket = null;
    };
  }
}
