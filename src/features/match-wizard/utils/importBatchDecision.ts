import type {
  DestinationSuggestion,
  ImportBatch,
  ImportDecision,
  ImportItem,
  SetImportItemDecisionInput,
} from '../../../shared/api/tauri/bindings.gen';

export function destinationDecision(
  batch: ImportBatch,
  suggestion: DestinationSuggestion,
): ImportDecision {
  if (suggestion.kind === 'create_canonical') return 'create_canonical';
  if (suggestion.kind === 'specific_target') return 'keep_specific_target';
  if (batch.targetMode === 'specific' && suggestion.objectId !== batch.targetObjectId) {
    return 'reallocate';
  }
  return 'confirm';
}

export function buildProceedDecision(
  batch: ImportBatch,
  item: ImportItem,
): SetImportItemDecisionInput | null {
  const suggestion = item.destinationObjectId
    ? item.destinationSuggestions.find(
        (candidate) => candidate.objectId === item.destinationObjectId,
      )
    : item.destinationSuggestions[0];
  const resolvedSuggestion = suggestion;
  if (resolvedSuggestion) {
    return {
      itemId: item.id,
      decision: destinationDecision(batch, resolvedSuggestion),
      destinationObjectId: resolvedSuggestion.objectId,
      destinationPath: resolvedSuggestion.targetPath,
      canonicalEntryKey: resolvedSuggestion.canonicalEntryKey,
      matchedAlias:
        item.canonicalSuggestions.find(
          (candidate) => candidate.entryKey === resolvedSuggestion.canonicalEntryKey,
        )?.matchedAlias ?? null,
    };
  }
  if (!item.destinationObjectId) return null;
  return {
    itemId: item.id,
    decision:
      batch.targetMode === 'specific' && item.destinationObjectId === batch.targetObjectId
        ? 'keep_specific_target'
        : 'reallocate',
    destinationObjectId: item.destinationObjectId,
    destinationPath: null,
    canonicalEntryKey: null,
    matchedAlias: null,
  };
}

export function buildSkipDecision(item: ImportItem): SetImportItemDecisionInput {
  return {
    itemId: item.id,
    decision: 'skip',
    destinationObjectId: null,
    destinationPath: null,
    canonicalEntryKey: null,
    matchedAlias: null,
  };
}
