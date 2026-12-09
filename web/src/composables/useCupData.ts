import {
  computed,
  getCurrentScope,
  inject,
  onScopeDispose,
  provide,
  shallowRef,
  type ComputedRef,
  type InjectionKey,
  type ShallowRef,
} from 'vue';
import { cupDatasets, type CupDataset } from 'virtual:cup-data';
import {
  FirebaseCupAdapter,
  StaticCupAdapter,
  type CupFeedAdapter,
  type CupFeedCallbacks,
} from '../adapters/firebaseCupAdapter';

/**
 * Lifecycle status of the shared Cup season data store.
 */
export type CupDataSourceStatus = 'connecting' | 'firebase' | 'fallback' | 'static';

/**
 * Discriminated result of resolving the Cup data source from query parameters and environment config.
 */
export type CupDataSourceSelection =
  | { readonly kind: 'firebase'; readonly rtdbUrl: string }
  | { readonly kind: 'static' };

/**
 * Reactive Cup season store shared across Cup Standings and Race Detail routes.
 */
export interface CupDataStore {
  readonly datasets: ShallowRef<readonly CupDataset[]>;
  readonly status: ShallowRef<CupDataSourceStatus>;
  readonly error: ShallowRef<string | null>;
  readonly selectedCupId: ShallowRef<string | null>;
  readonly activeDataset: ComputedRef<CupDataset | null>;
  readonly selectCup: (cupId: string) => void;
  readonly dispose: () => void;
}

/**
 * Options for constructing a {@link CupDataStore}.
 */
export interface CreateCupDataStoreOptions {
  readonly search?: string | undefined;
  readonly envRtdbUrl?: string | undefined;
  readonly staticDatasets?: readonly CupDataset[] | undefined;
  readonly createFirebaseAdapter?: ((rtdbUrl: string) => CupFeedAdapter) | undefined;
}

const CUP_DATA_KEY: InjectionKey<CupDataStore> = Symbol('CupDataStore');

function nonEmptyTrimmed(value: string | null | undefined): string | null {
  if (value === null || value === undefined) {
    return null;
  }
  const trimmed = value.trim();
  return trimmed.length > 0 ? trimmed : null;
}

/**
 * Selects Firebase RTDB or static `virtual:cup-data` according to URL query string and env config.
 */
export function selectCupSource(search: string, envRtdbUrl?: string): CupDataSourceSelection {
  const params = new URLSearchParams(search);
  if (params.get('source') === 'static') {
    return { kind: 'static' };
  }
  const rtdbUrl = nonEmptyTrimmed(params.get('rtdb')) ?? nonEmptyTrimmed(envRtdbUrl);
  if (rtdbUrl !== null) {
    return { kind: 'firebase', rtdbUrl };
  }
  return { kind: 'static' };
}

function reconcileSelectedCupId(
  currentId: string | null,
  nextDatasets: readonly CupDataset[],
): string | null {
  if (nextDatasets.length === 0) {
    return null;
  }
  if (currentId !== null && nextDatasets.some((dataset) => dataset.cupId === currentId)) {
    return currentId;
  }
  return nextDatasets[0]?.cupId ?? null;
}

function resolveActiveDataset(
  list: readonly CupDataset[],
  cupId: string | null,
): CupDataset | null {
  if (cupId === null) {
    return list[0] ?? null;
  }
  return list.find((dataset) => dataset.cupId === cupId) ?? list[0] ?? null;
}

interface MutableStoreShell extends Omit<CupDataStore, 'dispose'> {
  readonly applyStaticDatasets: (nextDatasets: readonly CupDataset[]) => void;
  readonly applyFirebaseDatasets: (nextDatasets: readonly CupDataset[]) => void;
  readonly applyFallback: (fallbackDatasets: readonly CupDataset[]) => void;
  readonly clearError: () => void;
}

function createMutableStoreShell(
  initialDatasets: readonly CupDataset[],
  initialStatus: CupDataSourceStatus,
): MutableStoreShell {
  const datasets = shallowRef<readonly CupDataset[]>(initialDatasets);
  const status = shallowRef<CupDataSourceStatus>(initialStatus);
  const error = shallowRef<string | null>(null);
  const selectedCupId = shallowRef<string | null>(initialDatasets[0]?.cupId ?? null);
  const activeDataset = computed<CupDataset | null>(() =>
    resolveActiveDataset(datasets.value, selectedCupId.value),
  );
  const selectCup = (cupId: string): void => {
    if (datasets.value.some((dataset) => dataset.cupId === cupId)) {
      selectedCupId.value = cupId;
    }
  };
  return {
    datasets,
    status,
    error,
    selectedCupId,
    activeDataset,
    selectCup,
    applyStaticDatasets(nextDatasets: readonly CupDataset[]): void {
      datasets.value = nextDatasets;
      selectedCupId.value = reconcileSelectedCupId(selectedCupId.value, nextDatasets);
    },
    applyFirebaseDatasets(nextDatasets: readonly CupDataset[]): void {
      status.value = 'firebase';
      error.value = null;
      datasets.value = nextDatasets;
      selectedCupId.value = reconcileSelectedCupId(selectedCupId.value, nextDatasets);
    },
    applyFallback(fallbackDatasets: readonly CupDataset[]): void {
      status.value = 'fallback';
      error.value = 'Firebase RTDB unavailable; showing static cup data.';
      datasets.value = fallbackDatasets;
      selectedCupId.value = reconcileSelectedCupId(selectedCupId.value, fallbackDatasets);
    },
    clearError(): void {
      error.value = null;
    },
  };
}

function createFirebaseCallbacks(
  shell: MutableStoreShell,
  staticFallback: readonly CupDataset[],
): CupFeedCallbacks {
  let hasReceivedFirebase = false;

  return {
    onDatasets(nextDatasets: readonly CupDataset[]): void {
      hasReceivedFirebase = true;
      shell.applyFirebaseDatasets(nextDatasets);
    },
    onConnectionChange(connected: boolean): void {
      if (connected) {
        shell.clearError();
        return;
      }
      if (!hasReceivedFirebase) {
        shell.applyFallback(staticFallback);
      }
    },
  };
}

function registerScopeCleanup(dispose: () => void): void {
  if (getCurrentScope() !== undefined) {
    onScopeDispose(dispose);
  }
}

function toPublicStore(shell: MutableStoreShell, dispose: () => void): CupDataStore {
  return {
    datasets: shell.datasets,
    status: shell.status,
    error: shell.error,
    selectedCupId: shell.selectedCupId,
    activeDataset: shell.activeDataset,
    selectCup: shell.selectCup,
    dispose,
  };
}

/**
 * Creates a reactive {@link CupDataStore} wired to Firebase RTDB or static Cup datasets with fallback.
 */
export function createCupDataStore(options: CreateCupDataStoreOptions = {}): CupDataStore {
  const staticDatasets = options.staticDatasets ?? cupDatasets;
  const selection = selectCupSource(options.search ?? '', options.envRtdbUrl);

  if (selection.kind === 'static') {
    const shell = createMutableStoreShell(staticDatasets, 'static');
    const unsubscribe = new StaticCupAdapter(staticDatasets).subscribe({
      onDatasets(nextDatasets: readonly CupDataset[]): void {
        shell.applyStaticDatasets(nextDatasets);
      },
      onConnectionChange: (): void => undefined,
    });
    registerScopeCleanup(unsubscribe);
    return toPublicStore(shell, unsubscribe);
  }

  const shell = createMutableStoreShell([], 'connecting');
  const adapter =
    options.createFirebaseAdapter?.(selection.rtdbUrl) ??
    new FirebaseCupAdapter({ rtdbUrl: selection.rtdbUrl });
  const unsubscribe = adapter.subscribe(createFirebaseCallbacks(shell, staticDatasets));
  registerScopeCleanup(unsubscribe);
  return toPublicStore(shell, unsubscribe);
}

/**
 * Provides a root-level {@link CupDataStore} to descendant routes via Vue's dependency injection.
 */
export function provideCupData(options: CreateCupDataStoreOptions = {}): CupDataStore {
  const store = createCupDataStore(options);
  provide(CUP_DATA_KEY, store);
  return store;
}

/**
 * Injects the shared {@link CupDataStore}, falling back to static `virtual:cup-data` when unprovided.
 */
export function useCupData(): CupDataStore {
  const injected = inject(CUP_DATA_KEY, null);
  if (injected !== null) {
    return injected;
  }
  const shell = createMutableStoreShell(cupDatasets, 'static');
  return toPublicStore(shell, (): void => undefined);
}
