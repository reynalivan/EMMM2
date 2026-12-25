import { useCallback, useMemo } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import { commands } from '../../../shared/api/tauri/bindings';
import { useActiveGame } from '@/entities/game';
import { runObjectBatchMutation } from './objectMutationCache';
import { useDeleteObject, useUpdateObject } from './useObjectMutations';
import { toast } from '@/shared/ui/toast';
import { extractFileInUsePayload } from '@/shared/lib/appError';
import type { GameSchema } from '@/entities/game-object';
import type { WorkspaceObjectNode } from '@/entities/workspace';
import { applyObjectCategoryAndRefresh, revealObjectInExplorer } from './sharedObjectActionOps';
import {
  buildSharedObjectActionState,
  buildSharedObjectDialogEvent,
  describeObjectMutationError,
  parseObjectHasModsError,
  type SharedObjectAction,
  sharedObjectActionsReducer,
} from './sharedObjectActionsState';
import { useSharedObjectSyncActions } from './useSharedObjectSyncActions';
import { publishRuntimeDescriptor } from '@/shared/lib/queryRefresh';
import { buildRuntimeMutationDescriptor } from '../optimistic/descriptorBuilders';
import {
  dispatchWorkspaceRuntimeEvent,
  getWorkspaceRuntimeState,
  useWorkspaceRuntimeSelector,
} from '../state/workspaceStoreBridge';
import { useWorkspaceSwitchActions } from './useWorkspaceSwitchActions';
import { isWorkspaceGameCurrent } from './workspaceSwitchOps';

interface SharedObjectActionsOptions {
  objects: WorkspaceObjectNode[];
  schema: GameSchema | undefined;
}

export function useSharedObjectActions(options: SharedObjectActionsOptions) {
  const { t } = useTranslation(['objects', 'common']);
  const { activeGame } = useActiveGame();
  const queryClient = useQueryClient();
  const deleteObjectMutation = useDeleteObject();
  const updateObject = useUpdateObject();
  const switchActions = useWorkspaceSwitchActions();
  const dialogState = useWorkspaceRuntimeSelector((state) => state.dialogState);

  const state = useMemo(() => buildSharedObjectActionState(dialogState), [dialogState]);

  const dispatch = useCallback((action: SharedObjectAction) => {
    const currentDialogState = getWorkspaceRuntimeState().dialogState;
    const reduced = sharedObjectActionsReducer(
      buildSharedObjectActionState(currentDialogState),
      action,
    );
    const event = buildSharedObjectDialogEvent(reduced, currentDialogState.kind);
    if (event) {
      dispatchWorkspaceRuntimeEvent(event);
    }
  }, []);

  const categoryNames = useMemo(
    () =>
      options.schema?.categories.map((category) => ({
        name: category.name,
        label: category.label ?? undefined,
      })) ?? [],
    [options.schema],
  );

  const setEditObject = useCallback(
    (object: WorkspaceObjectNode | null) => {
      if (!object) {
        dispatch({ type: 'closeEdit' });
        return;
      }

      dispatch({ type: 'openEdit', object });
    },
    [dispatch],
  );

  const setDeleteObjectDialog = useCallback(
    (next: { open: boolean; id: string; name: string }) => {
      if (!next.open) {
        dispatch({ type: 'closeDelete' });
        return;
      }

      dispatch({ type: 'openDelete', id: next.id, name: next.name });
    },
    [dispatch],
  );

  const setForceDeleteObjectDialog = useCallback(
    (next: { open: boolean; id: string; name: string; count: number }) => {
      if (!next.open) {
        dispatch({ type: 'closeForceDelete' });
        return;
      }

      dispatch({
        type: 'openForceDelete',
        id: next.id,
        name: next.name,
        count: next.count,
      });
    },
    [dispatch],
  );

  const syncActions = useSharedObjectSyncActions(activeGame);

  const handleDeleteObject = useCallback(
    (id: string) => {
      const object = options.objects.find((candidate) => candidate.id === id);
      if (!object) {
        return;
      }

      dispatch({ type: 'openDelete', id: object.id, name: object.name });
    },
    [dispatch, options.objects],
  );

  const confirmDeleteObject = useCallback(async () => {
    const { id, name } = state.deleteObjectDialog;
    const gameId = activeGame?.id;
    const closeMatchingDeleteDialog = () => {
      const currentDialog = getWorkspaceRuntimeState().dialogState;
      if (currentDialog.kind === 'objectDelete' && currentDialog.id === id) {
        dispatch({ type: 'closeDelete' });
      }
    };

    try {
      await deleteObjectMutation.mutateAsync({ id, force: false });
      closeMatchingDeleteDialog();
      if (gameId && !isWorkspaceGameCurrent(gameId)) return;
      toast.success(t('toasts.delete_success', { name }));
    } catch (error) {
      closeMatchingDeleteDialog();
      if (gameId && !isWorkspaceGameCurrent(gameId)) return;
      if (extractFileInUsePayload(error)) return;
      const count = parseObjectHasModsError(error);
      if (count !== null) {
        dispatch({ type: 'openForceDelete', id, name, count });
        return;
      }

      console.error('Failed to delete object:', error);
      toast.error(t('create_modal.error_message', { error: describeObjectMutationError(error) }));
    }
  }, [activeGame?.id, deleteObjectMutation, dispatch, state.deleteObjectDialog, t]);

  const confirmForceDeleteObject = useCallback(async () => {
    const { id, name } = state.forceDeleteObjectDialog;
    dispatch({ type: 'closeForceDelete' });

    try {
      await deleteObjectMutation.mutateAsync({ id, force: true });
      toast.success(t('toasts.delete_success', { name }));
    } catch (error) {
      if (extractFileInUsePayload(error)) return;
      console.error('Failed to force delete object:', error);
      toast.error(t('create_modal.error_message', { error: describeObjectMutationError(error) }));
    }
  }, [deleteObjectMutation, dispatch, state.forceDeleteObjectDialog, t]);

  const handleEdit = useCallback(
    (id: string) => {
      const object = options.objects.find((candidate) => candidate.id === id);
      if (!object) {
        return;
      }

      dispatch({ type: 'openEdit', object });
    },
    [dispatch, options.objects],
  );

  const handlePin = useCallback(
    async (id: string) => {
      const object = options.objects.find((candidate) => candidate.id === id);
      if (!object) {
        return;
      }
      const gameId = activeGame?.id;

      try {
        await runObjectBatchMutation({
          queryClient,
          mutation: async () => {
            await commands.pinObject(id, !object.is_pinned);
          },
        });

        if (gameId && !isWorkspaceGameCurrent(gameId)) return;
        toast.success(
          t(object.is_pinned ? 'toasts.pin_removed_one' : 'toasts.pin_added_one', { count: 1 }),
        );
      } catch (error) {
        if (gameId && !isWorkspaceGameCurrent(gameId)) return;
        console.error('Failed to pin object:', error);
        toast.error(t('create_modal.error_message', { error: describeObjectMutationError(error) }));
      }
    },
    [activeGame?.id, options.objects, queryClient, t],
  );

  const handleMoveCategory = useCallback(
    async (id: string, category: string, itemType: 'object' | 'folder') => {
      if (!activeGame) {
        return;
      }

      try {
        await applyObjectCategoryAndRefresh({
          activeGame,
          objectId: id,
          category,
          itemType,
          queryClient,
          updateObject,
        });
      } catch (error) {
        console.error('Failed to move category:', error);
        toast.error(t('create_modal.error_message', { error: describeObjectMutationError(error) }));
      }
    },
    [activeGame, queryClient, t, updateObject],
  );

  const toggleObjectMods = useCallback(
    async (objectId: string, enable: boolean) => {
      const object = options.objects.find((candidate) => candidate.id === objectId);
      if (!object) {
        return;
      }

      await switchActions.setNodeEnabled(object, enable, 'object_list');
    },
    [options.objects, switchActions],
  );

  const handleEnableObject = useCallback(
    (objectId: string) => toggleObjectMods(objectId, true),
    [toggleObjectMods],
  );

  const handleDisableObject = useCallback(
    (objectId: string) => toggleObjectMods(objectId, false),
    [toggleObjectMods],
  );

  const handleDisableObjectMods = useCallback(
    async (objectId: string) => {
      if (!activeGame) {
        return;
      }
      const gameId = activeGame.id;

      try {
        const result = await commands.disableObjectMods(gameId, objectId);
        if (!isWorkspaceGameCurrent(gameId)) return;
        if (result.success.length > 0) {
          toast.success(t('toasts.disabled_mods', { count: result.success.length }));
        } else if (result.failures.length === 0) {
          toast.info(t('toasts.no_enabled_mods'));
        }
        if (result.failures.length > 0) {
          toast.error(describeObjectMutationError(result.failures[0].error));
        }
        void publishRuntimeDescriptor(
          queryClient,
          buildRuntimeMutationDescriptor(['objectSwitch', 'folderSwitch']),
          'active',
        );
      } catch (error) {
        if (!isWorkspaceGameCurrent(gameId)) return;
        toast.error(describeObjectMutationError(error));
      }
    },
    [activeGame, queryClient, t],
  );

  const handleRevealInExplorer = useCallback(
    async (objectId: string) => {
      if (!activeGame) {
        return;
      }

      const object = options.objects.find((candidate) => candidate.id === objectId);
      try {
        await revealObjectInExplorer({
          activeGame,
          objectId,
          objectFolderPath: object?.folder_path,
        });
      } catch (error) {
        const message = error instanceof Error ? error.message : String(error);
        toast.error(message);
        void publishRuntimeDescriptor(
          queryClient,
          buildRuntimeMutationDescriptor('objectStructure'),
          'active',
        );
      }
    },
    [activeGame, options.objects, queryClient],
  );

  return {
    editObject: state.editObject,
    setEditObject,
    deleteObjectDialog: state.deleteObjectDialog,
    setDeleteObjectDialog,
    forceDeleteObjectDialog: state.forceDeleteObjectDialog,
    setForceDeleteObjectDialog,
    categoryNames,
    isSwitchPending: switchActions.isPending,
    isObjectSwitchPending: switchActions.isNodePending,
    getObjectPendingDesiredEnabled: switchActions.getPendingDesiredEnabled,
    handleDeleteObject,
    confirmDeleteObject,
    confirmForceDeleteObject,
    handleEdit,
    handlePin,
    handleMoveCategory,
    toggleObjectMods,
    handleEnableObject,
    handleDisableObject,
    handleDisableObjectMods,
    handleRevealInExplorer,
    handleSyncWithDb: syncActions.handleSyncWithDb,
  };
}
