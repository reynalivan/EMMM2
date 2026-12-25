import type {
  ConfidenceTier,
  DestinationMatchMethod,
  DestinationSuggestion,
  ImportItem,
  StableCategory,
} from '../../../shared/api/tauri/bindings.gen';

export const STABLE_CATEGORIES: StableCategory[] = ['Character', 'Weapon', 'UI', 'Other'];

export function confidenceBadgeClass(tier: ConfidenceTier): string {
  if (tier === 'high') return 'badge-success';
  if (tier === 'medium') return 'badge-warning';
  if (tier === 'low') return 'badge-info';
  return 'badge-ghost';
}

export function confidenceDotClass(tier: ConfidenceTier): string {
  if (tier === 'high') return 'bg-success';
  if (tier === 'medium') return 'bg-warning';
  if (tier === 'low') return 'bg-info';
  return 'bg-base-content/35';
}

export function confidenceTextClass(tier: ConfidenceTier): string {
  if (tier === 'high') return 'text-success';
  if (tier === 'medium') return 'text-warning';
  if (tier === 'low') return 'text-info';
  return 'text-base-content/60';
}

export function resolveDisplayedDestination(item: ImportItem): {
  proposed: DestinationSuggestion | null;
  selectedSuggestion: DestinationSuggestion | undefined;
  hasSelectedDestination: boolean;
  hasManualDestination: boolean;
  displayedSuggestion: DestinationSuggestion | null;
} {
  const suggestions = item.destinationSuggestions;
  const proposed = suggestions[0] ?? null;
  const selectedSuggestion = suggestions.find((suggestion) => {
    if (item.destinationObjectId !== null) return suggestion.objectId === item.destinationObjectId;
    if (item.destinationPath !== null) return suggestion.targetPath === item.destinationPath;
    return (
      suggestion.kind === 'create_canonical' &&
      item.selectedEntryKey !== null &&
      suggestion.canonicalEntryKey === item.selectedEntryKey
    );
  });
  const hasSelectedDestination =
    item.decision !== 'skip' &&
    Boolean(item.destinationObjectId || item.destinationPath || item.selectedEntryKey);
  const hasManualDestination = hasSelectedDestination && selectedSuggestion === undefined;
  const displayedSuggestion = selectedSuggestion ?? (hasSelectedDestination ? null : proposed);
  return {
    proposed,
    selectedSuggestion,
    hasSelectedDestination,
    hasManualDestination,
    displayedSuggestion,
  };
}

export function effectiveMatchMethod(
  suggestion: DestinationSuggestion | undefined,
): DestinationMatchMethod {
  if (!suggestion) return 'no_name_match';
  if (
    suggestion.matchMethod === 'no_name_match' &&
    (suggestion.kind === 'create_canonical' ||
      (suggestion.canonicalEntryKey !== null && suggestion.confidencePercentage >= 75))
  ) {
    return 'canonical_identity';
  }
  return suggestion.matchMethod ?? 'no_name_match';
}
