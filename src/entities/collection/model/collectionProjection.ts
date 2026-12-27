import type { CollectionSummary } from './collection';

export type CollectionSafetyFilter = 'all' | 'safe' | 'unsafe';

export interface SafetyClassifiable {
  is_safe: boolean;
  is_safety_classified: boolean;
}

/**
 * Canonical safety visibility rule shared by CollectionsPage, TopBar
 * CollectionContextControls, and any future quick-switcher surface.
 *
 * When `safeModeActive` is true, unsafe and unclassified collections are always
 * filtered out regardless of the current UI filter toggle.
 */
export function matchesCollectionSafetyFilter(
  item: SafetyClassifiable,
  filter: CollectionSafetyFilter,
  safeModeActive = false,
): boolean {
  if (safeModeActive || filter === 'safe') {
    return item.is_safety_classified && item.is_safe;
  }
  if (filter === 'unsafe') {
    return !item.is_safe;
  }
  return true;
}

export function filterCollectionsBySafety(
  collections: CollectionSummary[],
  filter: CollectionSafetyFilter,
  safeModeActive = false,
): CollectionSummary[] {
  if (!safeModeActive && filter === 'all') {
    return collections;
  }
  return collections.filter((collection) =>
    matchesCollectionSafetyFilter(collection, filter, safeModeActive),
  );
}
