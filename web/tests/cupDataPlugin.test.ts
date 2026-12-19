import { describe, expect, it } from 'vitest';
import { cupDataPlugin, shouldLoadStaticCupData } from '../src/plugins/cupDataPlugin';

describe('shouldLoadStaticCupData', () => {
  it('returns false when VITE_DISABLE_STATIC_CUP_DATA is true or 1 (case-insensitive, trimmed)', () => {
    expect(shouldLoadStaticCupData({ VITE_DISABLE_STATIC_CUP_DATA: 'true' })).toBe(false);
    expect(shouldLoadStaticCupData({ VITE_DISABLE_STATIC_CUP_DATA: 'TRUE' })).toBe(false);
    expect(shouldLoadStaticCupData({ VITE_DISABLE_STATIC_CUP_DATA: ' 1 ' })).toBe(false);
    expect(shouldLoadStaticCupData({ VITE_DISABLE_STATIC_CUP_DATA: '1' })).toBe(false);
  });

  it('returns true when VITE_DISABLE_STATIC_CUP_DATA is unset, empty, false, or 0', () => {
    expect(shouldLoadStaticCupData({})).toBe(true);
    expect(shouldLoadStaticCupData({ VITE_DISABLE_STATIC_CUP_DATA: '' })).toBe(true);
    expect(shouldLoadStaticCupData({ VITE_DISABLE_STATIC_CUP_DATA: 'false' })).toBe(true);
    expect(shouldLoadStaticCupData({ VITE_DISABLE_STATIC_CUP_DATA: '0' })).toBe(true);
  });
});

describe('cupDataPlugin', () => {
  it('emits an empty cupDatasets module when static cup data is disabled', () => {
    const plugin = cupDataPlugin({ env: { VITE_DISABLE_STATIC_CUP_DATA: 'true' } });
    const resolveId = plugin.resolveId;
    const load = plugin.load;
    if (typeof resolveId !== 'function' || typeof load !== 'function') {
      throw new Error('Expected function hooks on cupDataPlugin');
    }
    const callResolve = resolveId as (id: string) => string | null;
    const callLoad = load as (id: string) => string | null;

    expect(callResolve('virtual:cup-data')).toBe('\0virtual:cup-data');
    expect(callLoad('\0virtual:cup-data')).toBe('export const cupDatasets = [];');
  });
});
