import { useCallback } from 'react';
import type { QueryClient } from '@tanstack/react-query';
import type { WorkspaceExplorerNode, WorkspaceSwitchInput } from '@/entities/workspace';
import {
  dispatchWorkspaceRuntimeEvent,
  getWorkspaceRuntimeState,
} from '../state/workspaceStoreBridge';
import {
  applyWorkspaceSwitchEffects,
  executeWorkspaceSwitch,
  isWorkspaceGameCurrent,
  nextWorkspaceIntentRevision,
  type WorkspaceSwitchEffectsOptions,
} from './workspaceSwitchOps';
import {
  addRecordAlias,
  folderPathPendingKey,
  removeRecordAliases,
  retainSwitchRefresh,
  switchRecord,
} from './switchPendingState';
import { dialogFolder, showFolderDiskCommitToast } from './workspaceSwitchActionHelpers';
import {
  createSyncErrorHandlers,
  dispatchPostCommitDuplicateWarning,
  handleBlockedModSwitch,
  type SwitchResult,
} from './workspaceSwitchIntentRunner';

interface UseWorkspaceSwitchDialogResolversParams {
  activeGameId: string | undefined;
  activationBlocksMutations: boolean;
  queryClient: QueryClient;
}

export function useWorkspaceSwitchDialogResolvers({
  activeGameId,
  activationBlocksMutations,
  queryClient,
}: UseWorkspaceSwitchDialogResolversParams) {
  const commitDialogSwitchResult = useCallback(
    (
      gameId: string,
      targetPath: string,
      expectedIdentity: string | null | undefined,
      result: SwitchResult,
    ) => {
      const pendingKey = folderPathPendingKey(gameId, targetPath, expectedIdentity ?? undefined);
      const record = switchRecord(pendingKey);
      record.physicalIdentity = expectedIdentity ?? record.physicalIdentity;
      if (typeof result.source_epoch === 'string') {
        record.sourceEpochHint = result.source_epoch;
      }
      if (result.primary_path && typeof result.disk_revision === 'number') {
        record.diskObservation = {
          path: result.primary_path,
          enabled: true,
          revision: result.disk_revision,
          sourceEpoch: typeof result.source_epoch === 'string' ? result.source_epoch : undefined,
        };
        removeRecordAliases(pendingKey, record);
        addRecordAlias(gameId, pendingKey, record, result.primary_path);
      }
      const revision = nextWorkspaceIntentRevision();
      record.revision = revision;
      record.syncError = undefined;
      record.syncRefreshPaused = undefined;
      const syncOptions: WorkspaceSwitchEffectsOptions = {
        gameId,
        ...createSyncErrorHandlers(gameId, pendingKey, record, revision),
      };
      const settled = applyWorkspaceSwitchEffects(queryClient, result, 'folderSwitch', syncOptions);
      retainSwitchRefresh(
        gameId,
        pendingKey,
        record,
        revision,
        result.disk_revision,
        result.source_epoch ?? undefined,
        settled,
        () =>
          applyWorkspaceSwitchEffects(queryClient, result, 'folderSwitch', {
            ...syncOptions,
            replayPathRewrites: false,
          }),
      );
    },
    [queryClient],
  );

  const resolveDuplicateSwitch = useCallback(
    async (
      folder: Pick<WorkspaceExplorerNode, 'path' | 'filesystem_identity'> | null,
      resolution: 'force_enable' | 'enable_only_this',
      enableDisabledAncestors: boolean = false,
      parentEnableConfirmation: string | null = null,
    ) => {
      if (!folder || !activeGameId || activationBlocksMutations) {
        return null;
      }

      const input: WorkspaceSwitchInput = {
        game_id: activeGameId,
        target: {
          kind: 'mod_path',
          value: folder.path,
          ...(folder.filesystem_identity ? { expected_identity: folder.filesystem_identity } : {}),
        },
        desired_enabled: true,
        resolution,
        enable_disabled_ancestors: enableDisabledAncestors,
        parent_enable_confirmation: parentEnableConfirmation,
        origin_surface: 'folder_grid',
      };
      const result = await executeWorkspaceSwitch(input);
      if (!result || !isWorkspaceGameCurrent(input.game_id)) {
        return null;
      }
      if (
        handleBlockedModSwitch(
          result,
          dialogFolder(folder.path, undefined, null, folder.filesystem_identity),
          input,
          enableDisabledAncestors,
          parentEnableConfirmation,
        ) ||
        (resolution === 'force_enable' && !result.primary_path)
      ) {
        return null;
      }

      showFolderDiskCommitToast(activeGameId, result, true);
      commitDialogSwitchResult(activeGameId, folder.path, folder.filesystem_identity, result);
      dispatchWorkspaceRuntimeEvent({ type: 'DIALOG_CLOSED', kind: 'modDuplicateWarning' });
      return result.primary_path;
    },
    [activeGameId, activationBlocksMutations, commitDialogSwitchResult],
  );

  const resolveDuplicateForceEnable = useCallback(
    (
      folder: Pick<WorkspaceExplorerNode, 'path' | 'filesystem_identity'> | null,
      enableDisabledAncestors: boolean = false,
      parentEnableConfirmation: string | null = null,
    ) =>
      resolveDuplicateSwitch(
        folder,
        'force_enable',
        enableDisabledAncestors,
        parentEnableConfirmation,
      ),
    [resolveDuplicateSwitch],
  );

  const resolveDuplicateEnableOnly = useCallback(
    (
      folder: Pick<WorkspaceExplorerNode, 'path' | 'filesystem_identity'> | null,
      enableDisabledAncestors: boolean = false,
      parentEnableConfirmation: string | null = null,
    ) =>
      resolveDuplicateSwitch(
        folder,
        'enable_only_this',
        enableDisabledAncestors,
        parentEnableConfirmation,
      ),
    [resolveDuplicateSwitch],
  );

  const resolveParentEnable = useCallback(async () => {
    const dialogState = getWorkspaceRuntimeState().dialogState;
    if (dialogState.kind !== 'folderEnableParent' || activationBlocksMutations) {
      return null;
    }

    const confirmedInput: WorkspaceSwitchInput = {
      ...dialogState.resumeInput,
      enable_disabled_ancestors: true,
      parent_enable_confirmation: dialogState.requirement.confirmation_token,
    };
    const result = await executeWorkspaceSwitch(confirmedInput);
    if (!result || !isWorkspaceGameCurrent(confirmedInput.game_id)) {
      return null;
    }

    if (
      handleBlockedModSwitch(
        result,
        dialogState.folder,
        confirmedInput,
        true,
        dialogState.requirement.confirmation_token,
      ) ||
      !result.primary_path ||
      !activeGameId
    ) {
      return null;
    }

    showFolderDiskCommitToast(activeGameId, result, true);
    commitDialogSwitchResult(
      activeGameId,
      dialogState.folder.path,
      dialogState.folder.filesystem_identity,
      result,
    );
    dispatchWorkspaceRuntimeEvent({ type: 'DIALOG_CLOSED', kind: 'folderEnableParent' });
    dispatchPostCommitDuplicateWarning(
      result,
      dialogFolder(
        result.primary_path,
        dialogState.folder.name,
        dialogState.folder.id,
        dialogState.folder.filesystem_identity,
      ),
      true,
      dialogState.requirement.confirmation_token,
    );
    return result.primary_path;
  }, [activeGameId, activationBlocksMutations, commitDialogSwitchResult]);

  return {
    resolveParentEnable,
    resolveDuplicateForceEnable,
    resolveDuplicateEnableOnly,
  };
}
