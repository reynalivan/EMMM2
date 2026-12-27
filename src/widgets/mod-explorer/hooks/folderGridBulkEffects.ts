import type { QueryClient } from '@tanstack/react-query';
import { thumbnailKeys } from '@/entities/mod';
import type { BulkResult, WorkspaceExplorerBulkAction } from '@/shared/api/tauri/bindings.gen';
import {
  applyRuntimeEffects,
  applyRuntimeMutationResult,
  buildQueryRemovalDescriptor,
  buildRuntimeMutationDescriptor,
  buildWorkspacePathRewritesDescriptor,
  commitToggleRewrites,
  parseRenameConflict,
  publishCollectionReferenceImpact,
  showWorkspaceRenameConflictDialog,
} from '@/features/workspace-runtime';
import { notifyCommittedMutationSyncWarning } from '@/shared/lib/committedMutationWarning';
import { refreshInBackground, showBulkResult } from './folderGridBulkHelpers';

const NON_TOGGLE_REFRESH_KEYS = {
  delete: ['workspaceStructure', 'workspaceRuntime', 'dashboardKeybindings'],
  set_safety: 'safetyClassification',
  move_to_object: 'workspaceStructure',
} as const;

export function buildRetryIdentities(
  retryPaths: string[],
  committedIdentities: [string, string][] | undefined,
  fallbackIdentities: [string, string][],
): [string, string][] | undefined {
  const identityByPath = new Map(committedIdentities ?? fallbackIdentities);
  const retryIdentities = retryPaths.flatMap((path) => {
    const identity = identityByPath.get(path);
    return identity ? [[path, identity] as [string, string]] : [];
  });
  return retryIdentities.length > 0 ? retryIdentities : undefined;
}

export function applyBulkMutationEffects(params: {
  queryClient: QueryClient;
  gameId: string;
  action: WorkspaceExplorerBulkAction;
  result: BulkResult;
  hasPendingToggle: boolean;
  onToggleSettled?: () => void;
}): void {
  const { queryClient, gameId, action, result, hasPendingToggle, onToggleSettled } = params;

  if (action.kind !== 'toggle' && result.path_rewrites.length > 0) {
    applyRuntimeEffects(
      queryClient,
      buildWorkspacePathRewritesDescriptor(result.path_rewrites, []),
    );
  }
  if (action.kind === 'delete' || action.kind === 'move_to_object') {
    const removedPaths =
      action.kind === 'move_to_object'
        ? result.path_rewrites.map((rewrite) => rewrite.old_path)
        : result.success;
    applyRuntimeEffects(
      queryClient,
      buildQueryRemovalDescriptor(
        removedPaths.map((path) => thumbnailKeys.folder(path)),
        [],
      ),
    );
  }

  if (action.kind === 'toggle') {
    const { settled } = commitToggleRewrites(queryClient, {
      gameId,
      rewrites: result.path_rewrites,
      sourceEpoch:
        'source_epoch' in result && typeof result.source_epoch === 'string'
          ? result.source_epoch
          : undefined,
      diskRevision: result.disk_revision,
      affectedPaths: result.success,
      descriptor: buildRuntimeMutationDescriptor('folderSwitch'),
    });
    refreshInBackground(settled.then(onToggleSettled), 'workspace');
  } else {
    const refreshKey =
      action.kind in NON_TOGGLE_REFRESH_KEYS
        ? NON_TOGGLE_REFRESH_KEYS[action.kind as keyof typeof NON_TOGGLE_REFRESH_KEYS]
        : 'folderMetadataPreview';
    refreshInBackground(
      applyRuntimeMutationResult(
        queryClient,
        refreshKey as Parameters<typeof applyRuntimeMutationResult>[1],
      ),
      'workspace',
    );
  }

  refreshInBackground(
    publishCollectionReferenceImpact(queryClient, result.collection_impact),
    'collections',
  );
  notifyCommittedMutationSyncWarning(result);
  if (action.kind === 'toggle') {
    const folderCollision = result.failures.find((failure) => parseRenameConflict(failure.error));
    if (folderCollision) {
      void showWorkspaceRenameConflictDialog(gameId, folderCollision.error);
    }
  }
  if (action.kind !== 'toggle' || !hasPendingToggle) {
    showBulkResult(action, result);
  }
}
