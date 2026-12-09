import { inject, provide, type InjectionKey } from 'vue';
import { isRecord } from './parsers';

/**
 * Default local Firebase RTDB Emulator port configured in `firebase.json`.
 */
export const DEFAULT_EMULATOR_RTDB_PORT = 9005;

/**
 * Standard Firebase Hosting runtime config endpoint served by both Hosting Emulator and CDN.
 */
export const FIREBASE_HOSTING_INIT_PATH = '/__/firebase/init.json';

const DEFAULT_RTDB_URL_KEY: InjectionKey<string | undefined> = Symbol('DefaultRtdbUrl');

/**
 * Options for {@link discoverHostingRtdbUrl}.
 */
export interface DiscoverHostingRtdbOptions {
  readonly search: string;
  readonly hostname: string;
  readonly envRtdbUrl?: string | undefined;
  readonly emulatorPort?: number | undefined;
  readonly fetchFn?: ((input: string, init?: RequestInit) => Promise<Response>) | undefined;
}

function nonEmptyTrimmed(value: unknown): string | null {
  if (typeof value !== 'string') {
    return null;
  }
  const trimmed = value.trim();
  return trimmed.length > 0 ? trimmed : null;
}

/**
 * Returns `true` when `hostname` refers to the local loopback interface.
 */
export function isLoopbackHost(hostname: string): boolean {
  const lower = hostname.trim().toLowerCase();
  return lower === '127.0.0.1' || lower === 'localhost' || lower === '[::1]' || lower === '::1';
}

function hasExplicitSourceOverride(params: URLSearchParams): boolean {
  const source = params.get('source');
  return source === 'static' || source === 'local';
}

function hasExplicitEndpointParam(params: URLSearchParams): boolean {
  return (
    nonEmptyTrimmed(params.get('ws')) !== null ||
    nonEmptyTrimmed(params.get('rtdb')) !== null
  );
}

/**
 * Returns `true` when no query parameter or build env already pins the data transport.
 */
export function shouldProbeHostingInit(search: string, envRtdbUrl?: string): boolean {
  if (nonEmptyTrimmed(envRtdbUrl) !== null) {
    return false;
  }
  const params = new URLSearchParams(search);
  return !hasExplicitSourceOverride(params) && !hasExplicitEndpointParam(params);
}

function isEmulatorInitPayload(raw: Record<string, unknown>, projectId: string): boolean {
  return raw.apiKey === 'fake-api-key' || projectId.startsWith('demo-');
}

function isHttpOrHttpsUrl(raw: string): boolean {
  return raw.startsWith('http://') || raw.startsWith('https://');
}

/**
 * Maps Firebase Hosting's `/__/firebase/init.json` payload to the active RTDB endpoint URL.
 */
export function resolveRtdbUrlFromHostingInit(
  raw: unknown,
  hostname: string,
  emulatorPort: number = DEFAULT_EMULATOR_RTDB_PORT,
): string | null {
  if (!isRecord(raw)) {
    return null;
  }
  const projectId = nonEmptyTrimmed(raw.projectId);
  if (projectId !== null && isLoopbackHost(hostname) && isEmulatorInitPayload(raw, projectId)) {
    return `http://127.0.0.1:${emulatorPort}?ns=${projectId}-default-rtdb`;
  }
  const databaseUrl = nonEmptyTrimmed(raw.databaseURL);
  return databaseUrl !== null && isHttpOrHttpsUrl(databaseUrl) ? databaseUrl : null;
}

async function parseJsonResponse(response: Response): Promise<unknown> {
  if (!response.ok) {
    return null;
  }
  const contentType = response.headers.get('content-type') ?? '';
  if (!contentType.toLowerCase().includes('json')) {
    return null;
  }
  return response.json();
}

async function fetchJsonSafely(
  fetchFn: (input: string, init?: RequestInit) => Promise<Response>,
): Promise<unknown> {
  try {
    const response = await fetchFn(FIREBASE_HOSTING_INIT_PATH, { cache: 'no-store' });
    return await parseJsonResponse(response);
  } catch {
    return null;
  }
}

/**
 * Probes Firebase Hosting `/__/firebase/init.json` when no explicit endpoint override is active.
 */
export async function discoverHostingRtdbUrl(
  options: DiscoverHostingRtdbOptions,
): Promise<string | null> {
  const configured = nonEmptyTrimmed(options.envRtdbUrl);
  if (configured !== null) {
    return configured;
  }
  if (!shouldProbeHostingInit(options.search)) {
    return null;
  }
  const fetchFn = options.fetchFn ?? ((input, init) => fetch(input, init));
  const payload = await fetchJsonSafely(fetchFn);
  return resolveRtdbUrlFromHostingInit(payload, options.hostname, options.emulatorPort);
}

/**
 * Provides the discovered default RTDB URL at application root for views such as `/live`.
 */
export function provideDefaultRtdbUrl(rtdbUrl: string | undefined): void {
  provide(DEFAULT_RTDB_URL_KEY, rtdbUrl);
}

/**
 * Returns the app-level discovered RTDB URL, falling back to `VITE_FIREBASE_RTDB_URL`.
 */
export function useDefaultRtdbUrl(): string | undefined {
  return inject(DEFAULT_RTDB_URL_KEY, import.meta.env.VITE_FIREBASE_RTDB_URL);
}
