import { effectScope } from 'vue';
import { describe, expect, it } from 'vitest';
import type { CupFeedAdapter, CupFeedCallbacks, LoadedCupDataset } from '../src/adapters/firebaseCupAdapter';
import { createCupDataStore, selectCupSource } from '../src/composables/useCupData';
import { computeCupStandings } from '../src/cup-aggregator/aggregate';
import type { CupConfig } from '../src/generated/CupConfig';

class FakeCupAdapter implements CupFeedAdapter {
  private callbacks: CupFeedCallbacks | null = null;
  public unsubscribed = false;

  public subscribe(callbacks: CupFeedCallbacks): () => void {
    this.callbacks = callbacks;
    return (): void => {
      this.unsubscribed = true;
      this.callbacks = null;
    };
  }

  public emitConnectionChange(connected: boolean): void {
    this.callbacks?.onConnectionChange(connected);
  }

  public emitDatasets(datasets: readonly LoadedCupDataset[]): void {
    this.callbacks?.onDatasets(datasets);
  }
}

function makeDataset(cupId: string, title: string): LoadedCupDataset {
  const config: CupConfig = {
    cupId,
    title,
    pointsByOverallRank: [25, 20, 16],
    participationPoints: 2,
    dropWorstNRaces: 0,
    timeTrialFirstBonus: 1,
    pilotAliases: {},
  };
  return {
    cupId,
    summary: computeCupStandings(config, []),
  };
}

describe('selectCupSource', () => {
  it('selects static or firebase RTDB URL according to query string and env config', () => {
    expect(
      selectCupSource('?source=static&rtdb=https://demo.firebaseio.com', 'https://env.firebaseio.com'),
    ).toEqual({ kind: 'static' });

    expect(
      selectCupSource('?rtdb=http://127.0.0.1:9005?ns=demo', 'https://env.firebaseio.com'),
    ).toEqual({ kind: 'firebase', rtdbUrl: 'http://127.0.0.1:9005?ns=demo' });

    expect(selectCupSource('', 'http://127.0.0.1:9005?ns=demo')).toEqual({
      kind: 'firebase',
      rtdbUrl: 'http://127.0.0.1:9005?ns=demo',
    });

    expect(selectCupSource('?rtdb=', '')).toEqual({ kind: 'static' });
  });
});

describe('createCupDataStore', () => {
  const STATIC_CUP = makeDataset('2025-static', 'Static Cup');
  const LIVE_CUP_A = makeDataset('2026-alpha', 'Alpha Cup');
  const LIVE_CUP_B = makeDataset('2026-beta', 'Beta Cup');

  it('starts in static mode when no RTDB URL is configured', () => {
    const scope = effectScope();
    const store = scope.run(() =>
      createCupDataStore({
        search: '',
        envRtdbUrl: '',
        staticDatasets: [STATIC_CUP],
      }),
    );
    if (store === undefined) {
      throw new Error('createCupDataStore returned undefined');
    }

    expect(store.status.value).toBe('static');
    expect(store.datasets.value).toEqual([STATIC_CUP]);
    expect(store.selectedCupId.value).toBe('2025-static');
    expect(store.activeDataset.value?.cupId).toBe('2025-static');

    scope.stop();
  });

  it('transitions from connecting to firebase, tracks selectedCupId, and cleans up on dispose', () => {
    const fakeAdapter = new FakeCupAdapter();
    const scope = effectScope();
    const store = scope.run(() =>
      createCupDataStore({
        search: '',
        envRtdbUrl: 'http://127.0.0.1:9005?ns=demo',
        staticDatasets: [STATIC_CUP],
        createFirebaseAdapter: () => fakeAdapter,
      }),
    );
    if (store === undefined) {
      throw new Error('createCupDataStore returned undefined');
    }

    expect(store.status.value).toBe('connecting');
    expect(store.datasets.value).toEqual([]);

    fakeAdapter.emitConnectionChange(true);
    fakeAdapter.emitDatasets([LIVE_CUP_A, LIVE_CUP_B]);

    expect(store.status.value).toBe('firebase');
    expect(store.selectedCupId.value).toBe('2026-alpha');

    store.selectCup('2026-beta');
    expect(store.selectedCupId.value).toBe('2026-beta');
    expect(store.activeDataset.value?.cupId).toBe('2026-beta');

    fakeAdapter.emitDatasets([LIVE_CUP_A]);
    expect(store.selectedCupId.value).toBe('2026-alpha');

    // Connection drop after snapshot does NOT revert to static fallback
    fakeAdapter.emitConnectionChange(false);
    expect(store.status.value).toBe('firebase');
    expect(store.datasets.value).toEqual([LIVE_CUP_A]);

    scope.stop();
    expect(fakeAdapter.unsubscribed).toBe(true);
  });

  it('falls back to static datasets if Firebase errors before first snapshot', () => {
    const fakeAdapter = new FakeCupAdapter();
    const scope = effectScope();
    const store = scope.run(() =>
      createCupDataStore({
        search: '',
        envRtdbUrl: 'http://127.0.0.1:9005?ns=demo',
        staticDatasets: [STATIC_CUP],
        createFirebaseAdapter: () => fakeAdapter,
      }),
    );
    if (store === undefined) {
      throw new Error('createCupDataStore returned undefined');
    }

    expect(store.status.value).toBe('connecting');
    fakeAdapter.emitConnectionChange(false);

    expect(store.status.value).toBe('fallback');
    expect(store.datasets.value).toEqual([STATIC_CUP]);
    expect(store.selectedCupId.value).toBe('2025-static');
    expect(store.error.value).not.toBeNull();

    scope.stop();
  });
});
