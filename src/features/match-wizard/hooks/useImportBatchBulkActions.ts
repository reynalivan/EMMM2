import { useRef, useState, type Dispatch, type SetStateAction } from 'react';
import type {
  DestinationSuggestion,
  ImportBatch,
  ImportDecision,
  ImportItem,
  SetImportItemDecisionInput,
} from '../../../shared/api/tauri/bindings.gen';
import {
  buildProceedDecision,
  buildSkipDecision,
  destinationDecision,
} from '../utils/importBatchDecision';

interface UseImportBatchBulkActionsOptions {
  batch: ImportBatch;
  selected: Set<string>;
  setSelected: Dispatch<SetStateAction<Set<string>>>;
  failedItems: ImportItem[];
  processing: boolean;
  onChooseDestination: (
    item: ImportItem,
    suggestion: DestinationSuggestion,
    decision: ImportDecision,
  ) => Promise<boolean | void>;
  onChooseManualTarget: (
    item: ImportItem,
    objectId: string,
    decision?: ImportDecision,
  ) => Promise<boolean | void>;
  onSkip: (item: ImportItem) => Promise<boolean | void>;
  onRunBulkUpdates?: (operation: () => Promise<void>) => Promise<void>;
  onChooseDecisionsBatch?: (decisions: SetImportItemDecisionInput[]) => Promise<boolean | void>;
}

export function useImportBatchBulkActions({
  batch,
  selected,
  setSelected,
  failedItems,
  processing,
  onChooseDestination,
  onChooseManualTarget,
  onSkip,
  onRunBulkUpdates,
  onChooseDecisionsBatch,
}: UseImportBatchBulkActionsOptions) {
  const [bulkBusy, setBulkBusy] = useState(false);
  const bulkInFlight = useRef(false);

  const removeProcessed = (processedIds: Set<string>) => {
    if (processedIds.size === 0) return;
    setSelected((previous) => new Set([...previous].filter((itemId) => !processedIds.has(itemId))));
  };

  const runWithBulkLock = async (fn: (processedIds: Set<string>) => Promise<void>) => {
    if (bulkInFlight.current || processing) return;
    bulkInFlight.current = true;
    setBulkBusy(true);
    const processedIds = new Set<string>();
    try {
      await fn(processedIds);
      removeProcessed(processedIds);
    } finally {
      bulkInFlight.current = false;
      setBulkBusy(false);
    }
  };

  const bulkProceed = () =>
    runWithBulkLock(async (processedIds) => {
      const candidates = batch.items.filter(
        (candidate) =>
          selected.has(candidate.id) &&
          ['awaiting_destination', 'ready', 'skipped'].includes(candidate.status),
      );
      if (onChooseDecisionsBatch) {
        const decisions: SetImportItemDecisionInput[] = [];
        for (const item of candidates) {
          if (item.status === 'ready' && item.decision !== 'skip') {
            processedIds.add(item.id);
            continue;
          }
          const decision = buildProceedDecision(batch, item);
          if (decision) decisions.push(decision);
        }
        if (decisions.length > 0 && (await onChooseDecisionsBatch(decisions)) !== false) {
          for (const decision of decisions) processedIds.add(decision.itemId);
        }
        return;
      }

      const execute = async () => {
        for (const item of candidates) {
          if (item.status === 'ready' && item.decision !== 'skip') {
            processedIds.add(item.id);
            continue;
          }
          const matchingSuggestion = item.destinationObjectId
            ? item.destinationSuggestions.find(
                (candidate) => candidate.objectId === item.destinationObjectId,
              )
            : item.destinationSuggestions[0];
          if (matchingSuggestion) {
            if (
              (await onChooseDestination(
                item,
                matchingSuggestion,
                destinationDecision(batch, matchingSuggestion),
              )) !== false
            ) {
              processedIds.add(item.id);
            }
          } else if (item.destinationObjectId) {
            if ((await onChooseManualTarget(item, item.destinationObjectId)) !== false) {
              processedIds.add(item.id);
            }
          }
        }
      };
      if (onRunBulkUpdates) await onRunBulkUpdates(execute);
      else await execute();
    });

  const runBulkSkip = (itemsToSkip: ImportItem[]) => {
    if (itemsToSkip.length === 0) return Promise.resolve();
    return runWithBulkLock(async (processedIds) => {
      const eligible = itemsToSkip.filter((item) =>
        ['awaiting_destination', 'ready', 'skipped', 'failed'].includes(item.status),
      );
      if (onChooseDecisionsBatch) {
        const decisions: SetImportItemDecisionInput[] = [];
        for (const item of eligible) {
          if (item.decision === 'skip' && item.status === 'skipped') {
            processedIds.add(item.id);
            continue;
          }
          decisions.push(buildSkipDecision(item));
        }
        if (decisions.length > 0 && (await onChooseDecisionsBatch(decisions)) !== false) {
          for (const decision of decisions) processedIds.add(decision.itemId);
        }
        return;
      }

      const execute = async () => {
        for (const item of eligible) {
          if (item.decision === 'skip' && item.status === 'skipped') {
            processedIds.add(item.id);
            continue;
          }
          if ((await onSkip(item)) !== false) {
            processedIds.add(item.id);
          }
        }
      };
      if (onRunBulkUpdates) await onRunBulkUpdates(execute);
      else await execute();
    });
  };

  return {
    bulkBusy,
    bulkProceed,
    bulkSkip: () => runBulkSkip(batch.items.filter((candidate) => selected.has(candidate.id))),
    skipFailed: () => runBulkSkip(failedItems),
  };
}
