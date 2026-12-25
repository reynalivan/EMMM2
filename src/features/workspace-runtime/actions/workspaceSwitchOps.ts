/**
 * Hook-free building blocks for Workspace Switch.
 *
 * Everything here is either pure (payload/descriptor/key builders) or a plain
 * async operation, so it can be tested without rendering a component.
 */

import type { QueryClient } from '@tanstack/react-query';
import { commands } from '../../../shared/api/tauri/bindings';
import { formatAppError } from '../../../shared/lib/appError';
import { openFileInUseRetryDialog } from './fileInUseRetry';
import { queryClient as applicationQueryClient } from '@/shared/lib/queryClient';
import { toast } from '@/shared/ui/toast';
import { offerQuickUndoToast } from '@/features/history/@x/workspace-runtime';
import i18next from '@/shared/i18n/config';
import type {
  WorkspaceImpact,
  WorkspaceNode,
  WorkspaceSwitchInput,
  WorkspaceSwitchResult,
} from '@/entities/workspace';
import { applyRuntimeEffects } from '../optimistic/applyOptimisticEffects';
import {
  markPatchedToggleRewritesHandled,
  patchExplorerPagesForToggleRewrites,
} from '../optimistic/explorerPageRewrite';
import {
  buildRuntimeMutationDescriptor,
  buildRefreshDescriptor,
  buildWorkspacePathRewritesDescriptor,
} from '../optimistic/descriptorBuilders';
import { notifyCommittedMutationSyncWarning } from '../../../shared/lib/committedMutationWarning';
import { canonicalPathKey, identityPathKey } from '@/shared/lib/pathKey';
import { scheduleWorkspaceSwitchRefresh } from './workspaceSwitchRefreshQueue';
export { scheduleWorkspaceSwitchRefresh } from './workspaceSwitchRefreshQueue';

import {
  ensureWorkspaceProjectionListener,
  isWorkspaceGameCurrent,
  isWorkspaceObjectNode,
  nextWorkspaceIntentRevision,
  projectionTracker,
  showWorkspaceRenameConflictDialog,
  type WorkspaceSwitchEffectsOptions,
  type WorkspaceSwitchFallbackClass,
} from './workspaceSwitchIntentHelpers';
export {
  admitWorkspaceIntentOverride,
  ensureWorkspaceProjectionListener,
  invalidateWorkspaceRootEpoch,
  isWorkspaceGameCurrent,
  isWorkspaceObjectNode,
  nextWorkspaceIntentRevision,
  parseRenameConflict,
  primeWorkspaceRootEpoch,
  recordWorkspaceProjectedRevision,
  showWorkspaceRenameConflictDialog,
  subscribeWorkspaceRootEpoch,
  waitForWorkspaceProjection,
  type WorkspaceRenameConflictPayload,
  type WorkspaceSwitchEffectsOptions,
  type WorkspaceSwitchFallbackClass,
  type WorkspaceSwitchSurface,
} from './workspaceSwitchIntentHelpers';

export function buildNodePendingKey(node: WorkspaceNode): string {
  if (isWorkspaceObjectNode(node)) {
    return `object:${node.id}`;
  }

  if (node.filesystem_identity) return `folder:physical:${node.filesystem_identity}`;
  return `folder:${node.id ?? canonicalPathKey(node.path) ?? node.path}`;
}

/** Immutable add/remove for the pending-key map backing the switch spinner. */
export function togglePendingKey(
  current: Record<string, boolean>,
  key: string,
  pending: boolean,
): Record<string, boolean> {
  if (pending) {
    return { ...current, [key]: true };
  }

  if (!current[key]) {
    return current;
  }

  const next = { ...current };
  delete next[key];
  return next;
}

export function buildSwitchRefreshDescriptor(
  impact: WorkspaceImpact | null | undefined,
  fallbackClass: WorkspaceSwitchFallbackClass,
) {
  if (!impact || impact.refresh_scopes.length === 0) {
    return buildRuntimeMutationDescriptor(fallbackClass);
  }

  return buildRefreshDescriptor(impact.refresh_scopes);
}

/** Runs the switch command, routing known failures to their dialogs. */
export function executeWorkspaceSwitch(
  input: WorkspaceSwitchInput,
  intentRevision = nextWorkspaceIntentRevision(),
): Promise<WorkspaceSwitchResult | null> {
  return (async () => {
    try {
      void ensureWorkspaceProjectionListener();
      const result = await commands.executeWorkspaceSwitch(input, intentRevision, null);
      if (isWorkspaceGameCurrent(input.game_id)) {
        notifyCommittedMutationSyncWarning(result);
        if (result.status === 'applied' && result.changed_folder_paths.length > 0) {
          void offerQuickUndoToast(
            applicationQueryClient,
            input.game_id,
            'toggle',
            i18next.t('history:activity.toggled_toast', {
              count: result.changed_folder_paths.length,
              defaultValue: `Toggled ${result.changed_folder_paths.length} mod(s).`,
            }),
          );
        }
      }
      return result;
    } catch (error) {
      if (!isWorkspaceGameCurrent(input.game_id)) {
        return null;
      }
      if (await showWorkspaceRenameConflictDialog(input.game_id, error)) {
        return null;
      }

      if (
        openFileInUseRetryDialog(
          error,
          { input },
          async ({
            input: retryInput,
            recoveryId,
          }: {
            input: WorkspaceSwitchInput;
            recoveryId?: string;
          }) => {
            const result = await commands.executeWorkspaceSwitch(
              retryInput,
              nextWorkspaceIntentRevision(),
              recoveryId ?? null,
            );
            if (result.status !== 'applied' && result.status !== 'noop') {
              throw new Error(i18next.t('common:file_in_use.retry_blocked'));
            }
            notifyCommittedMutationSyncWarning(result);
            await applyWorkspaceSwitchEffects(applicationQueryClient, result, 'folderSwitch', {
              gameId: retryInput.game_id,
            });
            return result;
          },
        )
      ) {
        return null;
      }

      toast.error(formatAppError(error));
      return null;
    }
  })();
}

/** Runs one all-or-nothing object batch through the workspace mutation pipeline. */
export function executeWorkspaceObjectBulkSwitch(
  gameId: string,
  objectIds: string[],
  desiredEnabled: boolean,
  intentRevision = nextWorkspaceIntentRevision(),
): Promise<WorkspaceSwitchResult | null> {
  return (async () => {
    try {
      void ensureWorkspaceProjectionListener();
      const result = await commands.executeWorkspaceObjectBulkSwitch(
        gameId,
        objectIds,
        desiredEnabled,
        intentRevision,
        null,
      );
      if (isWorkspaceGameCurrent(gameId)) {
        notifyCommittedMutationSyncWarning(result);
      }
      return result;
    } catch (error) {
      if (!isWorkspaceGameCurrent(gameId)) {
        return null;
      }
      if (
        openFileInUseRetryDialog(
          error,
          { gameId, objectIds, desiredEnabled },
          async ({
            recoveryId,
          }: {
            gameId: string;
            objectIds: string[];
            desiredEnabled: boolean;
            recoveryId?: string;
          }) => {
            const result = await commands.executeWorkspaceObjectBulkSwitch(
              gameId,
              objectIds,
              desiredEnabled,
              nextWorkspaceIntentRevision(),
              recoveryId ?? null,
            );
            if (result.status !== 'applied' && result.status !== 'noop') {
              throw new Error(i18next.t('common:file_in_use.retry_blocked'));
            }
            notifyCommittedMutationSyncWarning(result);
            await applyWorkspaceSwitchEffects(applicationQueryClient, result, 'objectSwitch', {
              gameId,
            });
            return result;
          },
        )
      ) {
        return null;
      }

      toast.error(formatAppError(error));
      return null;
    }
  })();
}

/**
 * The post-switch cache work every switch shape shares: replay the backend's
 * path rewrites, then publish the refresh scopes.
 *
 * The rewrite list is the backend's own account of what moved — empty for a
 * no-op — so the initial receipt replays it unconditionally. Reactivation
 * skips these historical rewrites and refreshes the current state instead.
 * Thumbnails are identity-keyed and survive a toggle, so nothing is dropped here.
 */
export function applyWorkspaceSwitchEffects(
  queryClient: QueryClient,
  result: WorkspaceSwitchResult,
  fallbackClass: WorkspaceSwitchFallbackClass,
  options: WorkspaceSwitchEffectsOptions = {},
): Promise<void> {
  if (options.gameId && !isWorkspaceGameCurrent(options.gameId)) {
    return Promise.resolve();
  }
  if (result.status === 'noop') return Promise.resolve();
  const sourceEpoch =
    'source_epoch' in result && typeof result.source_epoch === 'string'
      ? result.source_epoch
      : undefined;

  const descriptor =
    options.publish === false ? null : buildSwitchRefreshDescriptor(result.impact, fallbackClass);
  const seen = new Set<string>();
  const affectedPaths = (result.changed_folder_paths ?? []).filter((path) => {
    const key = identityPathKey(path) ?? path;
    if (seen.has(key)) {
      return false;
    }
    seen.add(key);
    return true;
  });

  const applyPathRewrites = () =>
    applyRuntimeEffects(
      queryClient,
      buildWorkspacePathRewritesDescriptor(result.impact.rewrites, []),
    );
  const deferPathRewrites =
    options.gameId && !projectionTracker.acceptsEpoch(options.gameId, sourceEpoch);
  if (options.replayPathRewrites !== false && !deferPathRewrites) applyPathRewrites();
  const patchedExplorerPages =
    options.replayPathRewrites !== false &&
    fallbackClass === 'folderSwitch' &&
    result.impact.rewrites.length > 0 &&
    !deferPathRewrites
      ? patchExplorerPagesForToggleRewrites(queryClient, result.impact.rewrites)
      : false;
  if (patchedExplorerPages && options.gameId) {
    markPatchedToggleRewritesHandled(options.gameId, result.impact.rewrites);
  }

  return scheduleWorkspaceSwitchRefresh(queryClient, {
    gameId: options.gameId,
    sourceEpoch,
    diskRevision: typeof result.disk_revision === 'number' ? result.disk_revision : null,
    descriptor,
    skipExplorerPages: patchedExplorerPages,
    affectedPaths,
    onSyncError: options.onSyncError,
    shouldNotifySyncError: options.shouldNotifySyncError,
    callbackKey: canonicalPathKey(result.primary_path) ?? undefined,
    afterEpochVerification:
      options.replayPathRewrites !== false && deferPathRewrites ? applyPathRewrites : undefined,
  });
}
