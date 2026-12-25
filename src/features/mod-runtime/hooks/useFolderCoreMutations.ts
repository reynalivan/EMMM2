import { useMutation, useQueryClient } from '@tanstack/react-query';
import type { QueryClient } from '@tanstack/react-query';
import i18next from 'i18next';
import { useAppStore } from '@/app/store';
import { commands } from '@/shared/api/tauri/bindings';
import { applyDiskReconcileResult } from '@/features/file-watcher/@x/mod-runtime';
import { toast } from '@/shared/ui/toast';
import type { GameConfig } from '@/entities/game';
import { thumbnailKeys } from '@/entities/mod';
import { publishRuntimeDescriptor } from '@/shared/lib/queryRefresh';
import { applyRuntimeEffects } from '@/features/workspace-runtime/@x/mod-runtime';
import {
  buildPathInvalidationDescriptor,
  buildPathRewriteDescriptor,
  buildQueryRemovalDescriptor,
  buildRuntimeMutationDescriptor,
} from '@/features/workspace-runtime/@x/mod-runtime';
import { formatAppError } from '@/shared/lib/appError';
import {
  openFileInUseRetryDialog,
  publishCollectionReferenceImpact,
} from '@/features/workspace-runtime/@x/mod-runtime';
import { notifyCommittedMutationSyncWarning } from '@/shared/lib/committedMutationWarning';
import { offerQuickUndoToast } from '@/features/history/@x/mod-runtime';

function isSameActiveGame(
  gameId: string | null | undefined,
  startedActiveGameId?: string | null,
): boolean {
  if (!gameId) return false;
  const activeGameId = useAppStore.getState().activeGameId;
  return activeGameId === gameId || (activeGameId === null && startedActiveGameId == null);
}

async function runDiskRepairRecovery(
  queryClient: ReturnType<typeof useQueryClient>,
  gameId: string | null,
) {
  if (!gameId || !isSameActiveGame(gameId)) {
    return;
  }

  toast.info(
    i18next.t('common:reconcile.syncing_from_disk', {
      defaultValue: 'Syncing changes from disk...',
    }),
    3000,
  );
  try {
    const result = await commands.reconcileDiskStateCmd(gameId, 'ManualRepair', null, true);
    if (!isSameActiveGame(gameId)) {
      return;
    }
    const settings = await commands.getSettings();
    const activeGame: GameConfig | null = settings.games.find((game) => game.id === gameId) ?? null;
    applyDiskReconcileResult(result, queryClient, activeGame);
    toast.success(
      i18next.t('common:reconcile.sync_complete', { defaultValue: 'Sync complete' }),
      2000,
    );
  } catch (error) {
    console.error('Disk repair recovery failed:', error);
    if (isSameActiveGame(gameId)) {
      toast.error(i18next.t('common:reconcile.sync_failed', { defaultValue: 'Sync failed' }), 3000);
    }
  }
}

/** A missing path means the DB drifted from disk — repair instead of erroring. */
function isMissingOnDisk(message: string): boolean {
  const lowered = message.toLowerCase();
  return lowered.includes('not found') || lowered.includes('os error 2');
}

/** Structure + conflict republish shared by every single-folder mutation. */
async function publishFolderStructureChange(queryClient: QueryClient): Promise<void> {
  await publishRuntimeDescriptor(
    queryClient,
    buildRuntimeMutationDescriptor(['workspaceStructure', 'folderConflictState']),
    'active',
  );
}

export function useRenameMod() {
  const queryClient = useQueryClient();

  const mutation = useMutation({
    mutationFn: (params: {
      folderPath: string;
      newName: string;
      gameId: string;
      recoveryId?: string;
    }) =>
      commands.renameModFolder(
        params.folderPath,
        params.newName,
        params.gameId,
        params.recoveryId ?? null,
      ),
    onMutate: () => ({ startedActiveGameId: useAppStore.getState().activeGameId }),
    onSuccess: async (result, variables, context) => {
      if (!isSameActiveGame(variables.gameId, context?.startedActiveGameId)) {
        return;
      }
      applyRuntimeEffects(
        queryClient,
        buildPathRewriteDescriptor(variables.folderPath, result.new_path, []),
      );
      await publishFolderStructureChange(queryClient);
      await publishCollectionReferenceImpact(queryClient, result.collection_impact);
      notifyCommittedMutationSyncWarning(result);
      void offerQuickUndoToast(
        queryClient,
        variables.gameId,
        'rename',
        i18next.t('history:activity.renamed_toast', { defaultValue: 'Renamed mod folder.' }),
        result.history_id,
      );
    },
    onError: (error, variables, context) => {
      if (!isSameActiveGame(variables.gameId, context?.startedActiveGameId)) {
        return;
      }
      if (openFileInUseRetryDialog(error, variables, mutation.mutateAsync)) {
        return;
      }

      const errorMessage = formatAppError(error);
      if (isMissingOnDisk(errorMessage)) {
        void runDiskRepairRecovery(queryClient, variables.gameId);
        return;
      }

      toast.error(
        i18next.t('common:reconcile.rename_failed', {
          error: errorMessage,
          defaultValue: `Rename failed: ${errorMessage}`,
        }),
      );
    },
  });

  return mutation;
}

export function useDeleteMod() {
  const queryClient = useQueryClient();

  const mutation = useMutation({
    // `gameId` names the mods root the path must sit inside; the backend
    // refuses to trash anything outside it, so it is no longer optional.
    mutationFn: (params: { path: string; gameId: string; recoveryId?: string }) =>
      commands.deleteMod(params.path, params.gameId, params.recoveryId ?? null),
    onMutate: () => ({ startedActiveGameId: useAppStore.getState().activeGameId }),
    onSuccess: async (result, variables, context) => {
      if (!isSameActiveGame(variables.gameId, context?.startedActiveGameId)) {
        return;
      }
      applyRuntimeEffects(
        queryClient,
        buildQueryRemovalDescriptor([thumbnailKeys.folder(variables.path)], []),
      );
      applyRuntimeEffects(queryClient, buildPathInvalidationDescriptor(variables.path, []));
      await publishFolderStructureChange(queryClient);
      await publishCollectionReferenceImpact(queryClient, result.collection_impact);
      notifyCommittedMutationSyncWarning(result);
      void offerQuickUndoToast(
        queryClient,
        variables.gameId,
        'delete',
        i18next.t('history:activity.deleted_toast', { defaultValue: 'Moved mod to Recycle Bin.' }),
        result.history_id,
      );
    },
    onError: (error, variables, context) => {
      if (!isSameActiveGame(variables.gameId, context?.startedActiveGameId)) {
        return;
      }
      if (openFileInUseRetryDialog(error, variables, mutation.mutateAsync)) {
        return;
      }

      const errorMessage = formatAppError(error);
      if (isMissingOnDisk(errorMessage)) {
        void runDiskRepairRecovery(queryClient, variables.gameId ?? null);
        return;
      }

      toast.error(
        i18next.t('common:reconcile.delete_failed', {
          error: errorMessage,
          defaultValue: `Delete failed: ${errorMessage}`,
        }),
      );
    },
  });

  return mutation;
}
