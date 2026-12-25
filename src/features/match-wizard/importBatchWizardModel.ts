import type { ImportItem } from '../../shared/api/tauri/bindings.gen';

export type ConfidenceFilter = 'all' | 'high' | 'medium' | 'low' | 'no_match' | 'errors';
export type SortMode = 'review' | 'confidence_desc' | 'name';

export const FILTERS: ConfidenceFilter[] = ['all', 'high', 'medium', 'low', 'no_match', 'errors'];

export function isUnresolved(item: ImportItem): boolean {
  return ['awaiting_category', 'awaiting_destination', 'discovered', 'staged'].includes(
    item.status,
  );
}

export function needsMetadataRecovery(item: ImportItem): boolean {
  return [
    'committing',
    'reconciling',
    'finalizing_metadata',
    'partial',
    'metadata_pending',
  ].includes(item.status);
}

export function isErrorItem(item: ImportItem): boolean {
  return (item.error !== null && !needsMetadataRecovery(item)) || item.status === 'failed';
}

export function filterMatches(item: ImportItem, filter: ConfidenceFilter): boolean {
  if (filter === 'all') return true;
  if (filter === 'errors') return isErrorItem(item);
  return !isErrorItem(item) && destinationMatch(item).tier === filter;
}

export function reviewWeight(item: ImportItem): number {
  if (needsMetadataRecovery(item)) return -2;
  if (item.error || item.status === 'failed') return -1;
  if (
    isUnresolved(item) &&
    (item.identityMatchStatus === 'needs_review' ||
      item.reviewGate.reasons.length > 0 ||
      item.diagnostics.length > 0 ||
      item.targetComparison !== null)
  ) {
    return 0;
  }
  const { tier } = destinationMatch(item);
  if (tier === 'no_match') return 1;
  if (tier === 'low') return 2;
  if (tier === 'medium') return 3;
  return 4;
}

export function destinationMatch(item: ImportItem): {
  confidencePercentage: number;
  tier: ImportItem['confidenceTier'];
} {
  const destination = item.destinationSuggestions[0];
  return destination
    ? { confidencePercentage: destination.confidencePercentage, tier: destination.confidenceTier }
    : { confidencePercentage: item.confidencePercentage, tier: item.confidenceTier };
}

export function initiallySelectedItemIds(items: ImportItem[]): Set<string> {
  return new Set(
    items
      .filter(
        (item) =>
          ((item.status === 'awaiting_destination' && item.decision === 'pending') ||
            (item.status === 'ready' && item.decision !== 'skip')) &&
          item.destinationSuggestions[0]?.confidenceTier === 'high',
      )
      .map((item) => item.id),
  );
}
