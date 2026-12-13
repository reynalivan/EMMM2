import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { useActiveGame } from '@/entities/game';
import { thumbnailKeys, type MoveStatus } from '@/entities/mod';
import {
  WORKSPACE_EXPLORER_BULK_SELECTION_LIMIT,
  toWorkspaceExplorerSelectionInput,
  workspaceExplorerSelectionCount,
} from '@/entities/workspace';
import type { BulkResult, WorkspaceExplorerBulkAction } from '@/shared/api/tauri/bindings.gen';
import { commands, sparse } from '@/shared/api/tauri/bindings';
import { formatAppError, isExplorerSnapshotExpired } from '@/shared/lib/appError';
import { toast } from '@/shared/ui/toast';
import {
  admitWorkspaceIntentOverride,
  applyRuntimeEffects,
  applyRuntimeMutationResult,
  buildQueryRemovalDescriptor,
  buildWorkspacePathRewritesDescriptor,
  clearFolderBulkPendingDesired,
  ensureWorkspaceProjectionListener,
  nextWorkspaceIntentRevision,
  parseRenameConflict,
  publishCollectionReferenceImpact,
  setFolderBulkPendingDesired,
  showWorkspaceRenameConflictDialog,
  scheduleWorkspaceSwitchRefresh,
  buildRuntimeMutationDescriptor,
  workspaceKeys,
} from '@/features/workspace-runtime';
import { notifyCommittedMutationSyncWarning } from '@/shared/lib/committedMutationWarning';
import { publishQueryInvalidations } from '@/shared/lib/queryRefresh';
import { useTranslation } from 'react-i18next';

import {
  buildToggleExecutionSnapshot,
  committedMoveSourcePaths,
  createBulkOperationId,
  createCompletedToggleReceipt,
  isActiveGame,
  refreshInBackground,
  sameToggleSelection,
  shouldClearCompletedToggleReceipt,
  showBulkResult,
  type BulkExecutionSnapshot,
  type BulkMoveSnapshot,
  type CompletedToggleReceipt,
  type FolderGridBulkOptions,
  type ToggleExecutionSnapshot,
} from './folderGridBulkHelpers';

const NON_TOGGLE_REFRESH_KEYS = {
  delete: ['workspaceStructure', 'workspaceRuntime', 'dashboardKeybindings'],
  set_safety: 'safetyClassification',
  move_to_object: 'workspaceStructure',
} as const;

function clearFolderDesiredForSnapshot(snapshot: ToggleExecutionSnapshot) {
  clearFolderBulkPendingDesired(
    snapshot.execution.gameId,
    snapshot.overlayPaths,
    snapshot.execution.intentRevision ?? 0,
  );
}

export function useFolderGridBulk({
  selection,
  explorerQuery,
  listingRevision,
  selectionStable = true,
  sortedFolders,
  clearGridSelection,
  removeGridSelectionPaths,
  openMoveDialog,
}: FolderGridBulkOptions) {
  const { t } = useTranslation(['grid']);
  const { activeGame } = useActiveGame();
  const activeGameId = activeGame?.id;
  const queryClient = useQueryClient();
  const [bulkTagOpen, setBulkTagOpen] = useState(false);
  const [bulkDeleteConfirm, setBulkDeleteConfirm] = useState(false);
  const [bulkMutationPending, setBulkMutationPending] = useState(false);
  const [bulkMoveSnapshot, setBulkMoveSnapshot] = useState<BulkMoveSnapshot | null>(null);
  const bulkMutationInFlight = useRef(false);
  const runningToggle = useRef<ToggleExecutionSnapshot | null>(null);
  const pendingToggle = useRef<ToggleExecutionSnapshot | null>(null);
  const completedToggleReceipt = useRef<CompletedToggleReceipt | null>(null);
  const selectionRef = useRef(selection);
  selectionRef.current = selection;
  const sortedFoldersRef = useRef(sortedFolders);
  sortedFoldersRef.current = sortedFolders;
  // Content-based key: a re-created but equal selection must not invalidate ownership.
  const selectionOwnershipKey = useMemo(
    () =>
      JSON.stringify([
        activeGameId,
        explorerQuery,
        selectionStable,
        selection.mode,
        selection.mode === 'explicit'
          ? [...selection.paths]
          : [selection.listingRevision, selection.totalMatching, ...selection.excludedPaths],
      ]),
    [activeGameId, explorerQuery, selection, selectionStable],
  );
  const selectionEpoch = useRef(0);
  useLayoutEffect(() => {
    selectionEpoch.current += 1;
    return () => {
      selectionEpoch.current += 1;
    };
  }, [selectionOwnershipKey]);

  useEffect(() => {
    const receipt = completedToggleReceipt.current;
    if (!receipt) {
      return;
    }
    if (
      shouldClearCompletedToggleReceipt(
        receipt,
        activeGameId,
        explorerQuery,
        selection,
        sortedFolders,
      )
    ) {
      completedToggleReceipt.current = null;
    }
  }, [activeGameId, explorerQuery, selection, sortedFolders]);

  const beginBulkMutation = useCallback(() => {
    if (bulkMutationInFlight.current) {
      return false;
    }
    bulkMutationInFlight.current = true;
    setBulkMutationPending(true);
    return true;
  }, []);
  const finishBulkMutation = useCallback(() => {
    bulkMutationInFlight.current = false;
    setBulkMutationPending(false);
  }, []);

  const executeBulkAction = useCallback(
    async (
      action: WorkspaceExplorerBulkAction,
      frozenSnapshot?: BulkExecutionSnapshot,
      togglePaths?: string[],
      onToggleSettled?: () => void,
      toggleIdentities?: [string, string][],
    ): Promise<BulkResult> => {
      let snapshot = frozenSnapshot;
      if (!snapshot) {
        if (!selectionStable || !activeGameId || !explorerQuery || !listingRevision) {
          throw new Error('No active explorer snapshot');
        }
        snapshot = {
          gameId: activeGameId,
          selection: toWorkspaceExplorerSelectionInput(
            selectionRef.current,
            explorerQuery,
            listingRevision,
          ),
        };
      }
      const execute = () =>
        action.kind === 'toggle' && togglePaths
          ? commands.bulkToggleMods(
              snapshot.gameId,
              togglePaths,
              action.enable,
              action.operation_id,
              snapshot.intentRevision ?? null,
              toggleIdentities ?? null,
              null,
            )
          : commands.executeWorkspaceExplorerBulk(
              {
                selection: snapshot.selection,
                action,
              },
              snapshot.intentRevision ?? null,
            );
      if (action.kind === 'toggle') {
        void ensureWorkspaceProjectionListener();
      }
      const result = await execute();
      if (!isActiveGame(snapshot.gameId)) {
        onToggleSettled?.();
        return result;
      }

      if (result.path_rewrites.length > 0) {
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
        const refresh = scheduleWorkspaceSwitchRefresh(queryClient, {
          gameId: snapshot.gameId,
          sourceEpoch:
            'source_epoch' in result && typeof result.source_epoch === 'string'
              ? result.source_epoch
              : undefined,
          diskRevision: result.disk_revision,
          affectedPaths: result.success,
          descriptor: buildRuntimeMutationDescriptor('folderSwitch'),
        });
        refreshInBackground(refresh.then(onToggleSettled), 'workspace');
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
        const folderCollision = result.failures.find((failure) =>
          parseRenameConflict(failure.error),
        );
        if (folderCollision) {
          void showWorkspaceRenameConflictDialog(snapshot.gameId, folderCollision.error);
        }
      }
      if (action.kind !== 'toggle' || pendingToggle.current === null) {
        showBulkResult(action, result);
      }
      return result;
    },
    [activeGameId, explorerQuery, listingRevision, queryClient, selectionStable],
  );

  const runBulkAction = useCallback(
    (action: WorkspaceExplorerBulkAction, onSuccess?: (result: BulkResult) => void) => {
      if (action.kind !== 'toggle') {
        completedToggleReceipt.current = null;
      }
      if (!selectionStable) {
        return;
      }
      const currentSelection = selectionRef.current;
      const currentSortedFolders = sortedFoldersRef.current;
      const selectionCount = workspaceExplorerSelectionCount(currentSelection);
      if (selectionCount === 0) {
        return;
      }
      if (selectionCount > WORKSPACE_EXPLORER_BULK_SELECTION_LIMIT) {
        toast.error(
          t('bulk.selection_limit', {
            limit: WORKSPACE_EXPLORER_BULK_SELECTION_LIMIT.toLocaleString('en-US'),
          }),
        );
        return;
      }
      let toggleSnapshot: ToggleExecutionSnapshot | null = null;
      if (action.kind === 'toggle') {
        if (!activeGameId || !explorerQuery || !listingRevision) {
          const receipt = completedToggleReceipt.current;
          if (
            !receipt ||
            currentSelection.mode !== 'explicit' ||
            receipt.gameId !== activeGameId ||
            receipt.queryKey !== JSON.stringify(explorerQuery)
          ) {
            completedToggleReceipt.current = null;
            toast.error(t('common:errors.explorer_snapshot_expired'));
            return;
          }
        }
        const intentRevision = nextWorkspaceIntentRevision();
        const built = buildToggleExecutionSnapshot({
          action,
          activeGameId,
          explorerQuery,
          listingRevision,
          selection: currentSelection,
          sortedFolders: currentSortedFolders,
          receipt: completedToggleReceipt.current,
          intentRevision,
        });
        if (built.clearReceipt) {
          completedToggleReceipt.current = null;
        }
        if (!built.snapshot) {
          toast.error(t('common:errors.explorer_snapshot_expired'));
          return;
        }
        toggleSnapshot = built.snapshot;
        if (bulkMutationInFlight.current) {
          const running = runningToggle.current;
          if (!running || !sameToggleSelection(running, toggleSnapshot)) {
            toast.error(t('common:errors.explorer_snapshot_expired'));
            return;
          }
          setFolderBulkPendingDesired(
            activeGameId,
            toggleSnapshot.overlayPaths,
            action.enable,
            intentRevision,
            toggleSnapshot.expectedIdentities,
          );
          const identitiesByPath = new Map(toggleSnapshot.expectedIdentities);
          admitWorkspaceIntentOverride(
            activeGameId,
            toggleSnapshot.overlayPaths.map((path) => {
              const identity = identitiesByPath.get(path);
              return {
                kind: 'mod_path',
                value: path,
                ...(identity ? { expected_identity: identity } : {}),
              };
            }),
            intentRevision,
          );
          pendingToggle.current = toggleSnapshot;
          return;
        }
      }
      if (!beginBulkMutation()) {
        return;
      }
      const originSelectionEpoch = selectionEpoch.current;
      const ownsSelection = () =>
        activeGameId !== undefined &&
        isActiveGame(activeGameId) &&
        selectionEpoch.current === originSelectionEpoch;
      if (toggleSnapshot) {
        setFolderBulkPendingDesired(
          toggleSnapshot.execution.gameId,
          toggleSnapshot.overlayPaths,
          toggleSnapshot.action.enable,
          toggleSnapshot.execution.intentRevision ?? 0,
          toggleSnapshot.expectedIdentities,
        );
      }
      const handleError = async (error: unknown) => {
        if (isExplorerSnapshotExpired(error) && explorerQuery) {
          const originQuery = { queryKey: workspaceKeys.explorerPages(explorerQuery), exact: true };
          if (ownsSelection()) {
            clearGridSelection();
            await queryClient.resetQueries(originQuery);
          } else {
            await publishQueryInvalidations(queryClient, [originQuery.queryKey], 'active');
          }
        }
        toast.error(formatAppError(error));
      };
      if (toggleSnapshot) {
        const runToggle = async () => {
          let next: ToggleExecutionSnapshot | null = toggleSnapshot;
          let committedIdentities: [string, string][] | undefined =
            toggleSnapshot.useCommittedIdentities ? toggleSnapshot.expectedIdentities : undefined;
          let committedPaths: string[] | null = committedIdentities?.length
            ? committedIdentities.map(([path]) => path)
            : null;
          while (next) {
            const current = next;
            runningToggle.current = current;
            try {
              const result = await executeBulkAction(
                current.action,
                current.execution,
                committedPaths ?? undefined,
                () => clearFolderDesiredForSnapshot(current),
                committedIdentities,
              );
              committedIdentities = result.expected_identities ?? undefined;
              committedPaths = committedIdentities?.length
                ? committedIdentities.map(([path]) => path)
                : null;
              completedToggleReceipt.current = isActiveGame(current.execution.gameId)
                ? createCompletedToggleReceipt(current, result)
                : null;
            } catch (error) {
              completedToggleReceipt.current = null;
              clearFolderDesiredForSnapshot(current);
              await handleError(error);
              committedPaths = null;
            }
            next = pendingToggle.current;
            pendingToggle.current = null;
            if (next && committedPaths === null) {
              clearFolderDesiredForSnapshot(next);
              toast.error(t('common:errors.explorer_snapshot_expired'));
              break;
            }
          }
        };
        void runToggle().finally(() => {
          runningToggle.current = null;
          finishBulkMutation();
        });
        return;
      }
      void executeBulkAction(action)
        .then((result) => {
          if (ownsSelection()) onSuccess?.(result);
        })
        .catch(handleError)
        .finally(finishBulkMutation);
    },
    [
      activeGameId,
      beginBulkMutation,
      clearGridSelection,
      executeBulkAction,
      explorerQuery,
      finishBulkMutation,
      listingRevision,
      queryClient,
      selectionStable,
      t,
    ],
  );

  const handleBulkToggle = useCallback(
    (enable: boolean) => {
      runBulkAction({ kind: 'toggle', enable, operation_id: createBulkOperationId('toggle') });
    },
    [runBulkAction],
  );

  const handleBulkTagRequest = useCallback(() => {
    if (!selectionStable) {
      return;
    }
    setBulkTagOpen(true);
  }, [selectionStable]);

  const handleBulkTagSubmit = useCallback(
    (tags: string[]) => {
      runBulkAction({ kind: 'update_info', update: sparse({ tags_add: tags }) });
    },
    [runBulkAction],
  );

  const handleBulkDeleteRequest = useCallback(() => {
    if (!selectionStable) {
      return;
    }
    setBulkDeleteConfirm(true);
  }, [selectionStable]);

  const handleBulkDeleteConfirm = useCallback(() => {
    runBulkAction({ kind: 'delete', operation_id: createBulkOperationId('delete') }, () => {
      setBulkDeleteConfirm(false);
      clearGridSelection();
    });
  }, [clearGridSelection, runBulkAction]);

  const handleBulkFavorite = useCallback(
    (favorite: boolean) => {
      runBulkAction({ kind: 'set_favorite', favorite });
    },
    [runBulkAction],
  );

  const handleBulkSafe = useCallback(
    (safe: boolean) => {
      runBulkAction({ kind: 'set_safety', safe });
    },
    [runBulkAction],
  );

  const handleBulkPin = useCallback(
    (pin: boolean) => {
      runBulkAction({ kind: 'set_pin', pin });
    },
    [runBulkAction],
  );

  const handleBulkMoveToObject = useCallback(() => {
    if (!selectionStable || !activeGameId || !explorerQuery || !listingRevision) {
      return;
    }
    const selectionCount = workspaceExplorerSelectionCount(selection);
    if (selectionCount > WORKSPACE_EXPLORER_BULK_SELECTION_LIMIT) {
      toast.error(
        t('bulk.selection_limit', {
          limit: WORKSPACE_EXPLORER_BULK_SELECTION_LIMIT.toLocaleString('en-US'),
        }),
      );
      return;
    }
    if (selection.mode !== 'explicit' || selection.paths.size === 0) {
      toast.error(t('bulk.move_requires_loaded_selection'));
      return;
    }

    const foldersByPath = new Map(sortedFolders.map((folder) => [folder.path, folder]));
    const exactPaths = Array.from(selection.paths);
    const firstSelected = foldersByPath.get(exactPaths[0]);
    if (!firstSelected || exactPaths.some((path) => !foldersByPath.has(path))) {
      toast.error(t('bulk.move_requires_loaded_selection'));
      return;
    }

    const selectionInput = toWorkspaceExplorerSelectionInput(
      selection,
      explorerQuery,
      listingRevision,
    );
    setBulkMoveSnapshot({
      gameId: activeGameId,
      paths: exactPaths,
      selection: {
        ...selectionInput,
        query: { ...selectionInput.query },
        selection: { mode: 'explicit', paths: [...exactPaths] },
      },
    });
    openMoveDialog(firstSelected);
  }, [
    activeGameId,
    explorerQuery,
    listingRevision,
    openMoveDialog,
    selection,
    selectionStable,
    sortedFolders,
    t,
  ]);

  const handleBulkMoveSubmit = useCallback(
    async (targetObjectId: string, status: MoveStatus, targetSubpath: string | null) => {
      if (!bulkMoveSnapshot) {
        throw new Error('The exact bulk move selection is unavailable');
      }
      if (!isActiveGame(bulkMoveSnapshot.gameId)) {
        throw new Error(t('bulk.move_requires_loaded_selection'));
      }
      if (!beginBulkMutation()) {
        throw new Error('A bulk operation is already running');
      }
      try {
        const result = await executeBulkAction(
          {
            kind: 'move_to_object',
            target_object_id: targetObjectId,
            target_subpath: targetSubpath,
            status,
          },
          bulkMoveSnapshot,
        );
        const committedPaths = committedMoveSourcePaths(bulkMoveSnapshot.paths, result);
        if (committedPaths.length > 0) {
          removeGridSelectionPaths(committedPaths);
        }
        if (result.success.length > 0) {
          toast.success(t('bulk.move_success', { count: result.success.length }));
        }
        if (result.failures.length > 0) {
          toast.error(
            t('bulk.move_failure', {
              count: result.failures.length,
              error: formatAppError(result.failures[0].error),
            }),
          );
        }
      } finally {
        finishBulkMutation();
      }
    },
    [
      beginBulkMutation,
      bulkMoveSnapshot,
      executeBulkAction,
      finishBulkMutation,
      removeGridSelectionPaths,
      t,
    ],
  );

  return {
    bulkMutationPending,
    bulkTagOpen,
    setBulkTagOpen,
    bulkDeleteConfirm,
    setBulkDeleteConfirm,
    bulkMovePaths: bulkMoveSnapshot?.paths ?? null,
    clearBulkMovePaths: () => setBulkMoveSnapshot(null),
    handleBulkToggle,
    handleBulkTagRequest,
    handleBulkTagSubmit,
    handleBulkDeleteRequest,
    handleBulkDeleteConfirm,
    handleBulkFavorite,
    handleBulkSafe,
    handleBulkPin,
    handleBulkMoveToObject,
    handleBulkMoveSubmit,
  };
}
