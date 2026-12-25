import type { MoveStatus } from '@/entities/mod';
import type { QueryClient } from '@tanstack/react-query';
import { commands } from '../../../shared/api/tauri/bindings';
import { applyRuntimeMutationResult } from '@/features/workspace-runtime/@x/mod-runtime';
import { applyRuntimeEffects } from '@/features/workspace-runtime/@x/mod-runtime';
import {
  buildQueryRemovalDescriptor,
  buildWorkspacePathRewritesDescriptor,
} from '@/features/workspace-runtime/@x/mod-runtime';
import { mergeRuntimeEffectDescriptors } from '@/features/workspace-runtime/@x/mod-runtime';
import { thumbnailKeys } from '@/entities/mod';
import { notifyCommittedMutationSyncWarning } from '../../../shared/lib/committedMutationWarning';
import { offerQuickUndoToast } from '@/features/history/@x/mod-runtime';
import i18next from 'i18next';
import { useAppStore } from '@/app/store';
import {
  openBulkFileInUseRetryDialog,
  openBulkFileLockErrorDialog,
} from '@/features/workspace-runtime/@x/mod-runtime';

interface MoveAndRefreshParams {
  queryClient: QueryClient;
  gameId: string;
  folderPaths: string[];
  targetObjectId: string;
  targetSubpath: string | null;
  status: MoveStatus;
  recoveryIds?: string[];
}

async function performMoveAndRefresh(params: MoveAndRefreshParams) {
  const startedActiveGameId = useAppStore.getState().activeGameId;
  const result = await commands.moveModsToObject(
    {
      game_id: params.gameId,
      folder_paths: params.folderPaths,
      target_object_id: params.targetObjectId,
      target_subpath: params.targetSubpath,
      status: params.status,
    },
    params.recoveryIds ?? null,
  );
  const currentActiveGameId = useAppStore.getState().activeGameId;
  if (
    currentActiveGameId !== params.gameId &&
    !(currentActiveGameId === null && startedActiveGameId === null)
  ) {
    return result;
  }

  applyRuntimeEffects(
    params.queryClient,
    mergeRuntimeEffectDescriptors(
      buildQueryRemovalDescriptor(
        result.path_rewrites.map((rewrite) => thumbnailKeys.folder(rewrite.old_path)),
        [],
      ),
      buildWorkspacePathRewritesDescriptor(result.path_rewrites, []),
    ),
  );
  await applyRuntimeMutationResult(params.queryClient, 'workspaceStructure');
  notifyCommittedMutationSyncWarning(result);
  if (result.path_rewrites.length > 0) {
    void offerQuickUndoToast(
      params.queryClient,
      params.gameId,
      'move',
      i18next.t('history:activity.moved_toast', {
        count: result.path_rewrites.length,
        defaultValue: `Moved ${result.path_rewrites.length} mod(s).`,
      }),
      result.history_id,
    );
  }
  return result;
}

export async function moveModsToObjectAndRefresh(params: MoveAndRefreshParams): Promise<void> {
  const variables = { ...params, paths: params.folderPaths };
  const retry = (retryVariables: typeof variables & { recoveryIds: string[] }) =>
    performMoveAndRefresh({ ...retryVariables, folderPaths: retryVariables.paths });
  let result;
  try {
    result = await performMoveAndRefresh(params);
  } catch (error) {
    openBulkFileLockErrorDialog(error, variables, retry);
    throw error;
  }
  if (result.failures.length > 0) {
    openBulkFileInUseRetryDialog(result, variables, retry);
    throw result.failures[0].error;
  }
}
