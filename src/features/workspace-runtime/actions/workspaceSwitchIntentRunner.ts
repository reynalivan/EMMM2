import type { QueryClient } from '@tanstack/react-query';
import type { WorkspaceSwitchInput } from '@/entities/workspace';
import { dispatchWorkspaceRuntimeEvent } from '../state/workspaceStoreBridge';
import {
  applyWorkspaceSwitchEffects,
  executeWorkspaceSwitch,
  isWorkspaceGameCurrent,
  type WorkspaceSwitchEffectsOptions,
} from './workspaceSwitchOps';
import {
  addRecordAlias,
  clearPendingDesired,
  markPending,
  publishPendingSnapshot,
  removeRecordAliases,
  retainSwitchRefresh,
  switchRecord,
  switchRecords,
  type SwitchRecord,
  type WorkspaceNodeSwitchOptions,
  type WorkspaceNodeSwitchOutcome,
} from './switchPendingState';
import type { dialogFolder } from './workspaceSwitchActionHelpers';

export type SwitchResult = NonNullable<Awaited<ReturnType<typeof executeWorkspaceSwitch>>>;

export function createDeferredPromise<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<T>((onResolve, onReject) => {
    resolve = onResolve;
    reject = onReject;
  });
  return { promise, resolve, reject };
}

export function createSyncErrorHandlers(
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

export function handleBlockedModSwitch(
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

export function dispatchPostCommitDuplicateWarning(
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

export function buildSwitchOutcome(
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

export type CoalescedStepOutcome = {
  path?: string | null;
  diskRevision?: number | null;
  sourceEpoch?: string;
  settled?: Promise<void>;
  resumeSync?: () => Promise<void>;
  updateAlias?: boolean;
  onSettledLatest?: () => void;
};

export function runCoalescedSwitchIntent<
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
