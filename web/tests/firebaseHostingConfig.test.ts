import { describe, expect, it, vi } from 'vitest';
import {
  discoverHostingRtdbUrl,
  resolveRtdbUrlFromHostingInit,
  shouldProbeHostingInit,
} from '../src/adapters/firebaseHostingConfig';

describe('shouldProbeHostingInit', () => {
  it('returns true only when no query override or env RTDB URL is configured', () => {
    expect(shouldProbeHostingInit('')).toBe(true);
    expect(shouldProbeHostingInit('?foo=bar')).toBe(true);
    expect(shouldProbeHostingInit('?rtdb=http://127.0.0.1:9005?ns=demo')).toBe(false);
    expect(shouldProbeHostingInit('?ws=ws://127.0.0.1:9000/ws')).toBe(false);
    expect(shouldProbeHostingInit('?source=static')).toBe(false);
    expect(shouldProbeHostingInit('?source=local')).toBe(false);
    expect(shouldProbeHostingInit('', 'http://127.0.0.1:9005?ns=demo')).toBe(false);
  });
});

describe('resolveRtdbUrlFromHostingInit', () => {
  it('maps emulator loopback init.json payloads to the local RTDB emulator port on 127.0.0.1', () => {
    const emulatorPayload = {
      projectId: 'demo-velocidrone-sim-cup',
      databaseURL: 'https://demo-velocidrone-sim-cup.firebaseio.com',
      apiKey: 'fake-api-key',
    };

    expect(resolveRtdbUrlFromHostingInit(emulatorPayload, '127.0.0.1')).toBe(
      'http://127.0.0.1:9005?ns=demo-velocidrone-sim-cup-default-rtdb',
    );
    expect(resolveRtdbUrlFromHostingInit(emulatorPayload, 'localhost')).toBe(
      'http://127.0.0.1:9005?ns=demo-velocidrone-sim-cup-default-rtdb',
    );
  });

  it('uses databaseURL directly on deployed Firebase Hosting', () => {
    const prodPayload = {
      projectId: 'velocidrone-prod',
      databaseURL: 'https://velocidrone-prod-default-rtdb.firebaseio.com',
      apiKey: 'AIzaSyRealKey',
    };

    expect(resolveRtdbUrlFromHostingInit(prodPayload, 'velocidrone-prod.web.app')).toBe(
      'https://velocidrone-prod-default-rtdb.firebaseio.com',
    );
  });

  it('returns null for malformed or missing fields', () => {
    expect(resolveRtdbUrlFromHostingInit(null, '127.0.0.1')).toBeNull();
    expect(resolveRtdbUrlFromHostingInit({ projectId: 'demo' }, 'my-app.web.app')).toBeNull();
  });
});

describe('discoverHostingRtdbUrl', () => {
  it('resolves the emulator RTDB URL when /__/firebase/init.json returns JSON', async () => {
    const fetchFn = vi.fn(async () =>
      new Response(
        JSON.stringify({
          projectId: 'demo-velocidrone-sim-cup',
          databaseURL: 'https://demo-velocidrone-sim-cup.firebaseio.com',
          apiKey: 'fake-api-key',
        }),
        { status: 200, headers: { 'content-type': 'application/json' } },
      ),
    );

    const url = await discoverHostingRtdbUrl({
      search: '',
      hostname: '127.0.0.1',
      fetchFn,
    });

    expect(url).toBe('http://127.0.0.1:9005?ns=demo-velocidrone-sim-cup-default-rtdb');
    expect(fetchFn).toHaveBeenCalledTimes(1);
  });

  it('returns null gracefully when SPA HTML fallback, 404, or network error occurs', async () => {
    const htmlFetch = vi.fn(async () =>
      new Response('<!doctype html><html></html>', {
        status: 200,
        headers: { 'content-type': 'text/html' },
      }),
    );
    expect(
      await discoverHostingRtdbUrl({ search: '', hostname: '127.0.0.1', fetchFn: htmlFetch }),
    ).toBeNull();

    const notFoundFetch = vi.fn(async () => new Response('Not found', { status: 404 }));
    expect(
      await discoverHostingRtdbUrl({ search: '', hostname: '127.0.0.1', fetchFn: notFoundFetch }),
    ).toBeNull();

    const rejectedFetch = vi.fn(async () => {
      throw new Error('network down');
    });
    expect(
      await discoverHostingRtdbUrl({ search: '', hostname: '127.0.0.1', fetchFn: rejectedFetch }),
    ).toBeNull();
  });

  it('returns preconfigured envRtdbUrl without fetching', async () => {
    const fetchFn = vi.fn();
    const url = await discoverHostingRtdbUrl({
      search: '',
      hostname: '127.0.0.1',
      envRtdbUrl: 'https://custom.firebaseio.com',
      fetchFn,
    });

    expect(url).toBe('https://custom.firebaseio.com');
    expect(fetchFn).not.toHaveBeenCalled();
  });
});
