import { useCallback, type Dispatch, type MutableRefObject, type SetStateAction } from 'react';
import { useTranslation } from 'react-i18next';
import { commands } from '../../../shared/api/tauri/bindings';
import type { ImportBatch, ImportBatchReport } from '../../../shared/api/tauri/bindings.gen';
import { formatAppError } from '../../../shared/lib/appError';
import { queryClient } from '@/shared/lib/queryClient';
import { publishQueryScopes } from '@/shared/lib/queryRefresh';
import { toast } from '@/shared/ui/toast';
import { needsMetadataRecovery } from '@/features/match-wizard/@x/import-batches';
import type { ImportWizardPhase } from '../useImportBatchWizardHost';

const COMMIT_REFRESH_SCOPES = [
  'modInbox',
  'workspaceViewModel',
  'objectRows',
  'objectCounts',
  'dashboard',
  'collections',
  'collectionRuntime',
] as const;

interface UseImportBatchCommitActionsOptions {
  batch: ImportBatch | null;
  relinkByBatchId: Record<string, boolean>;
  launchGenerationRef: MutableRefObject<number>;
  cancelInFlightRef: MutableRefObject<boolean>;
  setBatch: Dispatch<SetStateAction<ImportBatch | null>>;
  setResumableBatch: Dispatch<SetStateAction<ImportBatch | null>>;
  setBusyItemId: Dispatch<SetStateAction<string | null>>;
  setReport: Dispatch<SetStateAction<ImportBatchReport | null>>;
  setPhase: Dispatch<SetStateAction<ImportWizardPhase>>;
  isCurrentScope: (generation: number, gameId?: string) => boolean;
  reloadBatchOnly: (
    batchId: string,
    generation: number,
    expectedGameId?: string,
  ) => Promise<ImportBatch | null>;
  loadContext: (next: ImportBatch, generation: number) => Promise<void>;
}

export function useImportBatchCommitActions({
  batch,
  relinkByBatchId,
  launchGenerationRef,
  cancelInFlightRef,
  setBatch,
  setResumableBatch,
  setBusyItemId,
  setReport,
  setPhase,
  isCurrentScope,
  reloadBatchOnly,
  loadContext,
}: UseImportBatchCommitActionsOptions) {
  const { t } = useTranslation(['match_wizard']);

  const commitItems = useCallback(
    async (
      batchId: string,
      gameId: string,
      itemIds: string[],
      relinkCollectionReferences = false,
    ) => {
      const generation = launchGenerationRef.current;
      try {
        const result = await commands.commitImportBatch({
          batchId,
          itemIds,
          relinkCollectionReferences,
        });
        await publishQueryScopes(queryClient, [...COMMIT_REFRESH_SCOPES]);
        if (!isCurrentScope(generation, gameId)) return false;
        const reloaded = await reloadBatchOnly(batchId, generation, gameId);
        if (reloaded && result.createdCanonicalFolders > 0) {
          await loadContext(reloaded, generation);
        }
        if (isCurrentScope(generation, gameId)) {
          setReport(result);
        }
        return true;
      } catch (error) {
        if (isCurrentScope(generation, gameId)) {
          toast.error(t('errors.commit', { error: formatAppError(error) }));
          await reloadBatchOnly(batchId, generation, gameId).catch(() => undefined);
        }
        await publishQueryScopes(queryClient, ['modInbox']);
        return false;
      }
    },
    [isCurrentScope, launchGenerationRef, loadContext, reloadBatchOnly, setReport, t],
  );

  const commitBatch = useCallback(
    async (relinkCollectionReferences?: boolean) => {
      if (!batch) return;
      const effectiveRelink = relinkCollectionReferences ?? Boolean(relinkByBatchId[batch.id]);
      const recoverableItems = batch.items.filter(needsMetadataRecovery);
      const itemsToCommit =
        recoverableItems.length > 0
          ? recoverableItems
          : batch.items.filter((item) => item.status === 'ready');
      await commitItems(
        batch.id,
        batch.gameId,
        itemsToCommit.map((item) => item.id),
        effectiveRelink,
      );
    },
    [batch, commitItems, relinkByBatchId],
  );

  const retryItemRecovery = useCallback(
    async (itemId: string): Promise<boolean> => {
      if (!batch) return false;
      const gameId = batch.gameId;
      const generation = launchGenerationRef.current;
      const effectiveRelink = Boolean(relinkByBatchId[batch.id]);
      setBusyItemId(itemId);
      try {
        return await commitItems(batch.id, gameId, [itemId], effectiveRelink);
      } finally {
        if (isCurrentScope(generation, gameId)) {
          setBusyItemId(null);
        }
      }
    },
    [batch, commitItems, isCurrentScope, launchGenerationRef, relinkByBatchId, setBusyItemId],
  );

  const cancelBatch = useCallback(async () => {
    if (!batch || cancelInFlightRef.current) return;
    cancelInFlightRef.current = true;
    const batchId = batch.id;
    const gameId = batch.gameId;
    const generation = launchGenerationRef.current;
    try {
      await commands.cancelImportBatch(batchId);
      if (!isCurrentScope(generation, gameId)) return;
      launchGenerationRef.current += 1;
      await publishQueryScopes(queryClient, ['modInbox']);
      setBatch(null);
      setResumableBatch(null);
      setPhase('idle');
    } catch (error) {
      if (isCurrentScope(generation, gameId)) {
        toast.error(t('errors.update', { error: formatAppError(error) }));
      }
    } finally {
      cancelInFlightRef.current = false;
    }
  }, [
    batch,
    cancelInFlightRef,
    isCurrentScope,
    launchGenerationRef,
    setBatch,
    setPhase,
    setResumableBatch,
    t,
  ]);

  return {
    commitBatch,
    retryItemRecovery,
    cancelBatch,
  };
}
