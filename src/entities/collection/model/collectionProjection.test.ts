import { describe, expect, it } from 'vitest';
import type { CollectionSummary } from './collection';
import { filterCollectionsBySafety, matchesCollectionSafetyFilter } from './collectionProjection';

function makeCollection(overrides: Partial<CollectionSummary>): CollectionSummary {
  return {
    id: 'c1',
    name: 'Preset',
    is_safe: true,
    is_safety_classified: true,
    is_active: false,
    signature: null,
    updated_at: '2026-01-01T00:00:00Z',
    mod_count: 2,
    sync_ini_preferences: true,
    swaplock_mode: 'inherit',
    is_locked: false,
    ...overrides,
  };
}

describe('collectionProjection safety filtering', () => {
  const safeCol = makeCollection({ id: 'safe', is_safe: true, is_safety_classified: true });
  const unsafeCol = makeCollection({ id: 'unsafe', is_safe: false, is_safety_classified: true });
  const unclassifiedCol = makeCollection({
    id: 'unclassified',
    is_safe: true,
    is_safety_classified: false,
  });
  const all = [safeCol, unsafeCol, unclassifiedCol];

  it('hides unsafe and unclassified collections when Safe Mode is active even if filter is all', () => {
    expect(filterCollectionsBySafety(all, 'all', true).map((c) => c.id)).toEqual(['safe']);
  });

  it('filters safe, unsafe, and all consistently when Safe Mode is off', () => {
    expect(filterCollectionsBySafety(all, 'all', false).map((c) => c.id)).toEqual([
      'safe',
      'unsafe',
      'unclassified',
    ]);
    expect(filterCollectionsBySafety(all, 'safe', false).map((c) => c.id)).toEqual(['safe']);
    expect(filterCollectionsBySafety(all, 'unsafe', false).map((c) => c.id)).toEqual(['unsafe']);
    expect(matchesCollectionSafetyFilter(unclassifiedCol, 'safe', false)).toBe(false);
  });
});
