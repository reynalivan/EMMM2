import type { QueryClient } from '@tanstack/react-query';
import type { WorkspacePathRewrite } from '@/entities/workspace';
import { applyRuntimeEffects } from './applyOptimisticEffects';
import { buildWorkspacePathRewritesDescriptor } from './descriptorBuilders';
import type { RuntimeEffectDescriptor } from '../../../shared/lib/runtimeEffects';
import {
  markPatchedToggleRewritesHandled,
  patchExplorerPagesForToggleRewrites,
} from './explorerPageRewrite';
import { scheduleWorkspaceSwitchRefresh } from '../actions/workspaceSwitchRefreshQueue';

export interface CommitToggleRewritesParams {
  gameId?: string;
  rewrites: WorkspacePathRewrite[];
  sourceEpoch?: string;
  diskRevision: number | null;
  affectedPaths: string[];
  descriptor: RuntimeEffectDescriptor | null;
  /** Apply path/thumbnail rewrites before patching explorer pages. Defaults to true. */
  applyPathRewrites?: boolean;
  /** Whether explorer pages are eligible for in-place patching (e.g. folderSwitch, not deferred). Defaults to true. */
  patchExplorerPages?: boolean;
  onSyncError?: (error: unknown) => void;
  shouldNotifySyncError?: () => boolean;
  callbackKey?: string;
  afterEpochVerification?: () => void;
}

/**
 * Atomic seam for committing disk-confirmed toggle rewrites into React Query:
 * 1. Applies path/thumbnail rewrite effects (unless deferred/disabled).
 * 2. Patches loaded explorer pages in-place when eligible.
 * 3. Records the handled rewrite signature so the trailing watcher reconcile skips redundant refetch.
 * 4. Schedules the workspace switch refresh with `skipExplorerPages` set consistently.
 */
export function commitToggleRewrites(
  queryClient: QueryClient,
  params: CommitToggleRewritesParams,
): { patchedExplorerPages: boolean; settled: Promise<void> } {
  const {
    gameId,
    rewrites,
    sourceEpoch,
    diskRevision,
    affectedPaths,
    descriptor,
    applyPathRewrites = true,
    patchExplorerPages = true,
    onSyncError,
    shouldNotifySyncError,
    callbackKey,
    afterEpochVerification,
  } = params;

  if (applyPathRewrites && rewrites.length > 0) {
    applyRuntimeEffects(queryClient, buildWorkspacePathRewritesDescriptor(rewrites, []));
  }

  const hasInFlightExplorerPage =
    queryClient.isFetching({ queryKey: ['workspace', 'mods', 'explorer-page'] }) > 0;
  const patchedExplorerPages =
    patchExplorerPages && rewrites.length > 0 && !hasInFlightExplorerPage
      ? patchExplorerPagesForToggleRewrites(queryClient, rewrites)
      : false;

  if (patchedExplorerPages && gameId) {
    markPatchedToggleRewritesHandled(gameId, rewrites);
  }

  const settled = scheduleWorkspaceSwitchRefresh(queryClient, {
    gameId,
    sourceEpoch,
    diskRevision,
    descriptor,
    skipExplorerPages: patchedExplorerPages,
    affectedPaths,
    onSyncError,
    shouldNotifySyncError,
    callbackKey,
    afterEpochVerification,
  });

  return { patchedExplorerPages, settled };
}
