import { useCallback, useEffect, useMemo, useSyncExternalStore } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import { useActiveGame } from '@/entities/game';
import { useAppStore } from '@/app/store';
import { toast } from '@/shared/ui/toast';
import type {
  WorkspaceExplorerNode,
  WorkspaceNode,
  WorkspaceObjectNode,
  WorkspaceSwitchInput,
} from '@/entities/workspace';
import {
  dispatchWorkspaceRuntimeEvent,
  getWorkspaceRuntimeState,
} from '../state/workspaceStoreBridge';
import {
  admitWorkspaceIntentOverride,
  applyWorkspaceSwitchEffects,
  executeWorkspaceSwitch,
  isWorkspaceGameCurrent,
  isWorkspaceObjectNode,
  nextWorkspaceIntentRevision,
  primeWorkspaceRootEpoch,
  invalidateWorkspaceRootEpoch,
  type WorkspaceSwitchEffectsOptions,
  type WorkspaceSwitchSurface,
} from './workspaceSwitchOps';
import {
  addRecordAlias,
  clearPendingDesired,
  discardGameSwitchRecords,
  folderPathPendingKey,
  getPendingSnapshotVersion,
  markPending,
  nodePendingKey,
  publishPendingSnapshot,
  removeRecordAliases,
  retainSwitchRefresh,
  rootsByGame,
  setPendingDesired,
  subscribePendingSnapshot,
  switchRecord,
  switchRecords,
  type LatestFolderPathIntent,
  type LatestNodeToggleIntent,
  type WorkspaceNodeSwitchOptions,
  type WorkspaceNodeSwitchOutcome,
} from './switchPendingState';

export type { WorkspaceSwitchSurface } from './workspaceSwitchOps';
export {
  clearFolderBulkPendingDesired,
  clearObjectBulkPendingDesired,
  setFolderBulkPendingDesired,
  setObjectBulkPendingDesired,
} from './switchPendingState';

import {
  dialogFolder,
  showFolderDiskCommitToast,
  withLatestFolderPath,
} from './workspaceSwitchActionHelpers';

import type { QueryClient } from '@tanstack/react-query';
import type { SwitchRecord } from './switchPendingState';

type SwitchResult = NonNullable<Awaited<ReturnType<typeof executeWorkspaceSwitch>>>;

function createDeferredPromise<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<T>((onResolve, onReject) => {
    resolve = onResolve;
    reject = onReject;
  });
  return { promise, resolve, reject };
}

function createSyncErrorHandlers(
  gameId: string,
  pendingKey: string,
  record: SwitchRecord,
  requestedRevision: number,
): Pick<WorkspaceSwitchEffectsOptions, 'onSyncError' | 'shouldNotifySyncError'> {
  const isCurrent = () =>
    !record.syncRefreshPaused &&
    isWorkspaceGameCurrent(gameId) &&
    switchRecords.get(pendingKey) === record &&
    record.revision === requestedRevision;
  return {
    onSyncError: (error: unknown) => {
      if (!isCurrent()) return;
      record.syncError = error;
      publishPendingSnapshot();
    },
    shouldNotifySyncError: isCurrent,
  };
}

function handleBlockedModSwitch(
  result: SwitchResult,
  folder: ReturnType<typeof dialogFolder>,
  resumeInput: WorkspaceSwitchInput,
  enableDisabledAncestors: boolean,
  parentEnableConfirmation: string | null,
  shouldNotify: boolean = true,
): boolean {
  if (result.status === 'requires_parent_enable' && result.parent_enable_requirement) {
    if (shouldNotify) {
      dispatchWorkspaceRuntimeEvent({
        type: 'DIALOG_OPENED',
        dialog: {
          kind: 'folderEnableParent',
          folder,
          requirement: result.parent_enable_requirement,
          resumeInput,
        },
      });
    }
    return true;
  }
  if (result.status === 'requires_duplicate_resolution') {
    if (shouldNotify) {
      dispatchWorkspaceRuntimeEvent({
        type: 'DIALOG_OPENED',
        dialog: {
          kind: 'modDuplicateWarning',
          folder,
          duplicates: result.duplicates,
          requiresResolution: true,
          enableDisabledAncestors,
          parentEnableConfirmation,
        },
      });
    }
    return true;
  }
  return false;
}

function dispatchPostCommitDuplicateWarning(
  result: SwitchResult,
  folder: ReturnType<typeof dialogFolder>,
  enableDisabledAncestors: boolean,
  parentEnableConfirmation: string | null,
) {
  if (result.duplicates.length === 0) return;
  dispatchWorkspaceRuntimeEvent({
    type: 'DIALOG_OPENED',
    dialog: {
      kind: 'modDuplicateWarning',
      folder,
      duplicates: result.duplicates,
      requiresResolution: false,
      enableDisabledAncestors,
      parentEnableConfirmation,
    },
  });
}

function buildSwitchOutcome(
  queryClient: QueryClient,
  gameId: string,
  kind: 'folderSwitch' | 'objectSwitch',
  result: SwitchResult,
  options?: WorkspaceNodeSwitchOptions,
): WorkspaceNodeSwitchOutcome {
  const effectOptions: WorkspaceSwitchEffectsOptions = { ...options, gameId };
  const settled =
    kind === 'objectSwitch' && result.status === 'noop'
      ? Promise.resolve()
      : applyWorkspaceSwitchEffects(queryClient, result, kind, effectOptions);
  return {
    path: result.primary_path!,
    settled,
    resumeSync: () =>
      applyWorkspaceSwitchEffects(queryClient, result, kind, {
        ...effectOptions,
        replayPathRewrites: false,
      }),
    diskRevision: result.disk_revision,
    sourceEpoch:
      'source_epoch' in result && typeof result.source_epoch === 'string'
        ? result.source_epoch
        : undefined,
  };
}

const mountedConsumersByGame = new Map<string, number>();

export function useWorkspaceSwitchActions() {
  const { t } = useTranslation(['common', 'objects']);
  const queryClient = useQueryClient();
  const { activeGame } = useActiveGame();
  const activationBlocksMutations = useAppStore((state) => {
    if (!activeGame?.id) return false;
    const activation = state.gameActivationByGame?.[activeGame.id];
    return activation?.phase !== 'ready';
  });
  const activationGeneration = useAppStore((state) =>
    activeGame?.id ? state.gameActivationByGame?.[activeGame.id]?.generation : undefined,
  );
  useSyncExternalStore(
    subscribePendingSnapshot,
    getPendingSnapshotVersion,
    getPendingSnapshotVersion,
  );
  useEffect(() => {
    if (!activeGame?.id) return;
    const gameId = activeGame.id;
    mountedConsumersByGame.set(gameId, (mountedConsumersByGame.get(gameId) ?? 0) + 1);
    const root = activeGame.mod_path;
    const previousRoot = rootsByGame.get(gameId);
    if (previousRoot !== undefined && previousRoot !== root) {
      discardGameSwitchRecords(gameId);
      invalidateWorkspaceRootEpoch(gameId);
    }
    rootsByGame.set(gameId, root);
    let cancelled = false;
    if (!activationBlocksMutations) {
      void primeWorkspaceRootEpoch(gameId)
        .then(() => {
          if (cancelled || !isWorkspaceGameCurrent(gameId)) return;
          for (const [key, record] of switchRecords) {
            if (key.startsWith(`${gameId}:`)) record.resumeSync?.();
          }
        })
        .catch((error: unknown) => {
          console.warn('[WorkspaceSwitch] Could not observe current root epoch:', error);
        });
    }
    return () => {
      cancelled = true;
      const remaining = Math.max(0, (mountedConsumersByGame.get(gameId) ?? 1) - 1);
      if (remaining === 0) {
        mountedConsumersByGame.delete(gameId);
        // A receipt from this activation must refresh again even if its old promise settles after return.
        for (const [key, record] of switchRecords) {
          if (key.startsWith(`${gameId}:`) && record.resumeSync) record.syncRefreshPaused = true;
        }
      } else {
        mountedConsumersByGame.set(gameId, remaining);
      }
    };
  }, [activeGame?.id, activeGame?.mod_path, activationBlocksMutations, activationGeneration]);

  const setExplorerNodeEnabled = useCallback(
    async (
      node: WorkspaceExplorerNode,
      desiredEnabled: boolean,
      surface: WorkspaceSwitchSurface,
      options?: WorkspaceNodeSwitchOptions,
    ): Promise<WorkspaceNodeSwitchOutcome | null> => {
      if (!activeGame?.id || activationBlocksMutations) {
        return null;
      }
      if (node.filesystem_identity === null) {
        toast.error(t('common:errors.explorer_snapshot_expired'));
        return null;
      }

      const input: WorkspaceSwitchInput = {
        game_id: activeGame.id,
        target: {
          kind: 'mod_path',
          value: node.path,
          ...(node.filesystem_identity ? { expected_identity: node.filesystem_identity } : {}),
        },
        desired_enabled: desiredEnabled,
        resolution: 'normal',
        enable_disabled_ancestors: false,
        parent_enable_confirmation: null,
        origin_surface: surface,
      };
      const result = await executeWorkspaceSwitch(input, options?.intentRevision);
      if (result && typeof result.source_epoch === 'string') {
        options?.onSourceEpochResolved?.(result.source_epoch);
      }
      if (!result || !isWorkspaceGameCurrent(input.game_id)) {
        return null;
      }

      const folder = dialogFolder(node.path, node.name, node.id, node.filesystem_identity);
      const shouldNotifyResult = options?.shouldNotifyResult?.() !== false;
      if (handleBlockedModSwitch(result, folder, input, false, null, shouldNotifyResult)) {
        return null;
      }

      const nextPath = result.primary_path;
      if (!nextPath) {
        return null;
      }

      showFolderDiskCommitToast(activeGame.id, result, desiredEnabled, shouldNotifyResult);
      const outcome = buildSwitchOutcome(
        queryClient,
        activeGame.id,
        'folderSwitch',
        result,
        options,
      );
      if (shouldNotifyResult) {
        dispatchPostCommitDuplicateWarning(
          result,
          dialogFolder(nextPath, node.name, node.id, node.filesystem_identity),
          false,
          null,
        );
      }
      return outcome;
    },
    [activeGame, activationBlocksMutations, queryClient, t],
  );

  const setObjectNodeEnabled = useCallback(
    async (
      node: WorkspaceObjectNode,
      desiredEnabled: boolean,
      surface: WorkspaceSwitchSurface,
      options?: WorkspaceNodeSwitchOptions,
    ): Promise<WorkspaceNodeSwitchOutcome | null> => {
      // Explicit object enable/disable stays in Workspace Switch.
      // This path must not rely on Disk Reconcile or mod-toggle semantics.
      if (!activeGame) {
        return null;
      }
      if (activationBlocksMutations) {
        return null;
      }

      const gameId = activeGame.id;
      const result = await executeWorkspaceSwitch(
        {
          game_id: gameId,
          target: {
            kind: 'object_id',
            value: node.id,
          },
          desired_enabled: desiredEnabled,
          resolution: 'normal',
          enable_disabled_ancestors: false,
          parent_enable_confirmation: null,
          origin_surface: surface,
        },
        options?.intentRevision,
      );

      if (!result?.primary_path || !isWorkspaceGameCurrent(gameId)) {
        return null;
      }
      if (typeof result.source_epoch === 'string') {
        options?.onSourceEpochResolved?.(result.source_epoch);
      }

      return buildSwitchOutcome(queryClient, gameId, 'objectSwitch', result, options);
    },
    [activeGame, activationBlocksMutations, queryClient],
  );

  const executeNodeEnabled = useCallback(
    async (
      node: WorkspaceNode,
      desiredEnabled: boolean,
      surface: WorkspaceSwitchSurface,
      options?: WorkspaceNodeSwitchOptions,
    ): Promise<WorkspaceNodeSwitchOutcome | null> => {
      if (isWorkspaceObjectNode(node)) {
        return setObjectNodeEnabled(node, desiredEnabled, surface, options);
      }

      return setExplorerNodeEnabled(node, desiredEnabled, surface, options);
    },
    [setExplorerNodeEnabled, setObjectNodeEnabled],
  );

  type CoalescedStepOutcome = {
    path?: string | null;
    diskRevision?: number | null;
    sourceEpoch?: string;
    settled?: Promise<void>;
    resumeSync?: () => Promise<void>;
    updateAlias?: boolean;
    onSettledLatest?: () => void;
  };

  function runCoalescedSwitchIntent<
    TIntent extends {
      desiredEnabled: boolean;
      pendingRevision: number;
      completion: Promise<string | null>;
      resolve: (value: string | null) => void;
      reject: (reason?: unknown) => void;
    },
  >(
    gameId: string,
    pendingKey: string,
    record: ReturnType<typeof switchRecord>,
    intent: TIntent,
    clearSlot: () => void,
    executeStep: (
      requestedEnabled: boolean,
      requestedRevision: number,
    ) => Promise<CoalescedStepOutcome | null>,
  ): Promise<string | null> {
    markPending(pendingKey, true);
    const run = async () => {
      let clearDesiredAfterRefresh = false;
      try {
        while (true) {
          const requestedEnabled = intent.desiredEnabled;
          const requestedRevision = intent.pendingRevision;
          const outcome = await executeStep(requestedEnabled, requestedRevision);
          if (switchRecords.get(pendingKey) !== record || !isWorkspaceGameCurrent(gameId)) {
            intent.resolve(null);
            return;
          }
          if (outcome && typeof outcome.diskRevision === 'number' && outcome.path) {
            record.diskObservation = {
              path: outcome.path,
              enabled: requestedEnabled,
              revision: outcome.diskRevision,
              sourceEpoch: outcome.sourceEpoch,
            };
          }
          if (outcome?.path && outcome.updateAlias !== false) {
            removeRecordAliases(pendingKey, record);
            addRecordAlias(gameId, pendingKey, record, outcome.path);
          }
          if (
            intent.desiredEnabled !== requestedEnabled ||
            intent.pendingRevision !== requestedRevision
          ) {
            continue;
          }
          if (!outcome?.path) {
            intent.resolve(null);
            return;
          }
          clearDesiredAfterRefresh = true;
          retainSwitchRefresh(
            gameId,
            pendingKey,
            record,
            intent.pendingRevision,
            outcome.diskRevision ?? null,
            outcome.sourceEpoch,
            outcome.settled ?? Promise.resolve(),
            outcome.resumeSync ?? (() => Promise.resolve()),
          );
          outcome.onSettledLatest?.();
          intent.resolve(outcome.path);
          return;
        }
      } catch (error) {
        intent.reject(error);
      } finally {
        clearSlot();
        if (switchRecords.get(pendingKey) === record) markPending(pendingKey, false);
        if (!clearDesiredAfterRefresh) {
          clearPendingDesired(pendingKey, intent.pendingRevision);
        }
      }
    };
    void run();
    return intent.completion;
  }

  const submitNodeIntent = useCallback(
    (
      node: WorkspaceNode,
      desiredEnabled: boolean,
      surface: WorkspaceSwitchSurface,
      options?: WorkspaceSwitchEffectsOptions,
    ): Promise<string | null> => {
      if (!activeGame?.id || activationBlocksMutations) {
        return Promise.resolve(null);
      }
      const gameId = activeGame.id;
      const pendingKey = nodePendingKey(gameId, node);
      const record = switchRecord(pendingKey);
      if (!isWorkspaceObjectNode(node))
        record.physicalIdentity = node.filesystem_identity ?? record.physicalIdentity;
      if (!isWorkspaceObjectNode(node)) addRecordAlias(gameId, pendingKey, record, node.path);
      const pathIntent = record.pathIntent;
      if (pathIntent) {
        pathIntent.desiredEnabled = desiredEnabled;
        pathIntent.pendingRevision = setPendingDesired(pendingKey, desiredEnabled);
        admitWorkspaceIntentOverride(
          activeGame.id,
          [
            {
              kind: 'mod_path',
              value: pathIntent.path,
              ...(pathIntent.expectedIdentity
                ? { expected_identity: pathIntent.expectedIdentity }
                : {}),
            },
          ],
          pathIntent.pendingRevision,
        );
        return pathIntent.completion;
      }
      const existingIntent = record.nodeIntent;
      if (existingIntent) {
        existingIntent.desiredEnabled = desiredEnabled;
        existingIntent.pendingRevision = setPendingDesired(pendingKey, desiredEnabled);
        existingIntent.node = withLatestFolderPath(node, record.node);
        existingIntent.surface = surface;
        existingIntent.options = options;
        existingIntent.execute = executeNodeEnabled;
        admitWorkspaceIntentOverride(
          activeGame.id,
          [
            isWorkspaceObjectNode(existingIntent.node)
              ? { kind: 'object_id', value: existingIntent.node.id }
              : {
                  kind: 'mod_path',
                  value: existingIntent.node.path,
                  ...(existingIntent.node.filesystem_identity
                    ? { expected_identity: existingIntent.node.filesystem_identity }
                    : {}),
                },
          ],
          existingIntent.pendingRevision,
        );
        return existingIntent.completion;
      }

      const { promise: completion, resolve, reject } = createDeferredPromise<string | null>();
      const intent: LatestNodeToggleIntent = {
        desiredEnabled,
        pendingRevision: setPendingDesired(pendingKey, desiredEnabled),
        node: withLatestFolderPath(node, record.node),
        surface,
        options,
        execute: executeNodeEnabled,
        completion,
        resolve,
        reject,
      };
      record.nodeIntent = intent;

      return runCoalescedSwitchIntent(
        gameId,
        pendingKey,
        record,
        intent,
        () => {
          if (record.nodeIntent === intent) record.nodeIntent = undefined;
        },
        async (requestedEnabled, requestedRevision) => {
          const intentNode = intent.node;
          const outcome = await intent.execute(intentNode, requestedEnabled, intent.surface, {
            ...intent.options,
            intentRevision: requestedRevision,
            onSourceEpochResolved: (epoch) => {
              if (switchRecords.get(pendingKey) === record) record.sourceEpochHint = epoch;
            },
            ...createSyncErrorHandlers(gameId, pendingKey, record, requestedRevision),
            shouldNotifyResult: () =>
              switchRecords.get(pendingKey) === record &&
              record.nodeIntent === intent &&
              intent.pendingRevision === requestedRevision,
          });
          if (outcome?.path && !isWorkspaceObjectNode(intentNode)) {
            intent.node = { ...intentNode, path: outcome.path };
            record.node = intent.node;
          }
          if (!outcome) return null;
          return {
            ...outcome,
            updateAlias: Boolean(outcome.path && !isWorkspaceObjectNode(intentNode)),
          };
        },
      );
    },
    [activeGame, activationBlocksMutations, executeNodeEnabled],
  );

  const setNodeEnabled = submitNodeIntent;

  const toggleNode = useCallback(
    (node: WorkspaceNode, surface: WorkspaceSwitchSurface) => {
      if (!activeGame?.id) {
        return Promise.resolve(null);
      }
      const pendingKey = nodePendingKey(activeGame.id, node);
      const desiredEnabled = !(
        switchRecords.get(pendingKey)?.desiredEnabled ?? node.switch_state === 'enabled'
      );
      return submitNodeIntent(node, desiredEnabled, surface);
    },
    [activeGame, submitNodeIntent],
  );

  const setFolderPathEnabled = useCallback(
    (
      path: string,
      desiredEnabled: boolean,
      expectedIdentity?: string | null,
    ): Promise<string | null> => {
      if (!activeGame?.id || activationBlocksMutations) {
        return Promise.resolve(null);
      }
      if (expectedIdentity === null) {
        toast.error(t('common:errors.explorer_snapshot_expired'));
        return Promise.resolve(null);
      }
      const gameId = activeGame.id;
      const pendingKey = folderPathPendingKey(gameId, path, expectedIdentity ?? undefined);
      const record = switchRecord(pendingKey);
      if (record.nodeIntent && !isWorkspaceObjectNode(record.nodeIntent.node)) {
        return submitNodeIntent(record.nodeIntent.node, desiredEnabled, 'folder_grid');
      }
      record.physicalIdentity = expectedIdentity ?? record.physicalIdentity;
      addRecordAlias(gameId, pendingKey, record, path);
      const existing = record.pathIntent;
      if (existing) {
        existing.desiredEnabled = desiredEnabled;
        existing.pendingRevision = setPendingDesired(pendingKey, desiredEnabled);
        admitWorkspaceIntentOverride(
          gameId,
          [
            {
              kind: 'mod_path',
              value: existing.path,
              ...(existing.expectedIdentity
                ? { expected_identity: existing.expectedIdentity }
                : {}),
            },
          ],
          existing.pendingRevision,
        );
        return existing.completion;
      }

      const { promise: completion, resolve, reject } = createDeferredPromise<string | null>();
      const intent: LatestFolderPathIntent = {
        path,
        expectedIdentity: expectedIdentity ?? undefined,
        desiredEnabled,
        pendingRevision: setPendingDesired(pendingKey, desiredEnabled),
        completion,
        resolve,
        reject,
      };
      record.pathIntent = intent;
      return runCoalescedSwitchIntent(
        gameId,
        pendingKey,
        record,
        intent,
        () => {
          if (record.pathIntent === intent) record.pathIntent = undefined;
        },
        async (requestedEnabled, requestedRevision) => {
          const input: WorkspaceSwitchInput = {
            game_id: gameId,
            target: {
              kind: 'mod_path',
              value: intent.path,
              ...(intent.expectedIdentity ? { expected_identity: intent.expectedIdentity } : {}),
            },
            desired_enabled: requestedEnabled,
            resolution: 'normal',
            enable_disabled_ancestors: false,
            parent_enable_confirmation: null,
            origin_surface: 'folder_grid',
          };
          const result = await executeWorkspaceSwitch(input, requestedRevision);
          if (result && typeof result.source_epoch === 'string') {
            record.sourceEpochHint = result.source_epoch;
          }
          if (result?.primary_path) {
            intent.path = result.primary_path;
          }
          if (!result || switchRecords.get(pendingKey) !== record || !isWorkspaceGameCurrent(gameId)) {
            return {
              path: result?.primary_path ?? null,
              diskRevision: result?.disk_revision,
              sourceEpoch:
                result && 'source_epoch' in result && typeof result.source_epoch === 'string'
                  ? result.source_epoch
                  : undefined,
            };
          }
          if (
            intent.desiredEnabled !== requestedEnabled ||
            intent.pendingRevision !== requestedRevision
          ) {
            return {
              path: result.primary_path,
              diskRevision: result.disk_revision,
              sourceEpoch:
                'source_epoch' in result && typeof result.source_epoch === 'string'
                  ? result.source_epoch
                  : undefined,
            };
          }
          const folder = dialogFolder(intent.path, undefined, null, intent.expectedIdentity);
          if (handleBlockedModSwitch(result, folder, input, false, null) || !result.primary_path) {
            return null;
          }

          showFolderDiskCommitToast(gameId, result, requestedEnabled);
          const syncOptions: WorkspaceSwitchEffectsOptions = {
            gameId,
            ...createSyncErrorHandlers(gameId, pendingKey, record, requestedRevision),
          };
          const settled = applyWorkspaceSwitchEffects(
            queryClient,
            result,
            'folderSwitch',
            syncOptions,
          );
          const primaryPath = result.primary_path;
          return {
            path: primaryPath,
            diskRevision: result.disk_revision,
            sourceEpoch: result.source_epoch ?? undefined,
            settled,
            resumeSync: () =>
              applyWorkspaceSwitchEffects(queryClient, result, 'folderSwitch', {
                ...syncOptions,
                replayPathRewrites: false,
              }),
            onSettledLatest: () => {
              dispatchPostCommitDuplicateWarning(
                result,
                dialogFolder(primaryPath, undefined, null, intent.expectedIdentity),
                false,
                null,
              );
            },
          };
        },
      );
    },
    [activeGame, activationBlocksMutations, queryClient, submitNodeIntent, t],
  );

  const commitDialogSwitchResult = useCallback(
    (
      gameId: string,
      targetPath: string,
      expectedIdentity: string | null | undefined,
      result: NonNullable<Awaited<ReturnType<typeof executeWorkspaceSwitch>>>,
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
      const syncOptions: WorkspaceSwitchEffectsOptions = {
        gameId,
        ...createSyncErrorHandlers(gameId, pendingKey, record, revision),
      };
      const settled = applyWorkspaceSwitchEffects(
        queryClient,
        result,
        'folderSwitch',
        syncOptions,
      );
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
      if (!folder || !activeGame?.id || activationBlocksMutations) {
        return null;
      }

      const input: WorkspaceSwitchInput = {
        game_id: activeGame.id,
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

      showFolderDiskCommitToast(activeGame.id, result, true);
      commitDialogSwitchResult(activeGame.id, folder.path, folder.filesystem_identity, result);
      dispatchWorkspaceRuntimeEvent({ type: 'DIALOG_CLOSED', kind: 'modDuplicateWarning' });
      return result.primary_path;
    },
    [activeGame, activationBlocksMutations, commitDialogSwitchResult],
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
      !activeGame?.id
    ) {
      return null;
    }

    showFolderDiskCommitToast(activeGame.id, result, true);
    commitDialogSwitchResult(
      activeGame.id,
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
  }, [activeGame, activationBlocksMutations, commitDialogSwitchResult]);

  const isPending = activationBlocksMutations;

  const isNodePending = useCallback(
    (node: WorkspaceNode | null | undefined) => {
      if (!node) {
        return false;
      }
      return (
        activationBlocksMutations ||
        (activeGame?.id !== undefined &&
          switchRecords.get(nodePendingKey(activeGame.id, node))?.pending === true)
      );
    },
    [activationBlocksMutations, activeGame?.id, switchRecords],
  );

  const getPendingDesiredEnabled = useCallback(
    (node: WorkspaceNode | null | undefined) => {
      if (!node || !activeGame?.id) {
        return undefined;
      }
      return switchRecords.get(nodePendingKey(activeGame.id, node))?.desiredEnabled;
    },
    [activeGame?.id, switchRecords],
  );

  const getNodeSyncError = useCallback(
    (node: WorkspaceNode | null | undefined): unknown => {
      if (!node || !activeGame?.id) return undefined;
      return switchRecords.get(nodePendingKey(activeGame.id, node))?.syncError;
    },
    [activeGame?.id, switchRecords],
  );

  const getNodeDiskObservation = useCallback(
    (node: WorkspaceNode | null | undefined) => {
      if (!node || !activeGame?.id) return undefined;
      return switchRecords.get(nodePendingKey(activeGame.id, node))?.diskObservation;
    },
    [activeGame?.id, switchRecords],
  );

  return useMemo(
    () => ({
      isPending,
      isNodePending,
      getPendingDesiredEnabled,
      getNodeSyncError,
      getNodeDiskObservation,
      toggleNode,
      setNodeEnabled,
      setFolderPathEnabled,
      resolveParentEnable,
      resolveDuplicateForceEnable,
      resolveDuplicateEnableOnly,
    }),
    [
      getNodeDiskObservation,
      getNodeSyncError,
      getPendingDesiredEnabled,
      isNodePending,
      isPending,
      resolveDuplicateEnableOnly,
      resolveDuplicateForceEnable,
      resolveParentEnable,
      setFolderPathEnabled,
      setNodeEnabled,
      toggleNode,
    ],
  );
}
