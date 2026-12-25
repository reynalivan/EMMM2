/**
 * useBulkModMutations — Multi-selection mutation hooks for mod folders.
 *
 * Bulk toggle and favorite actions for explicit folder paths.
 */

import { useMutation, useQueryClient, type InfiniteData } from '@tanstack/react-query';
import type { WorkspaceExplorerPage, WorkspaceExplorerQuery } from '@/entities/workspace';
import { workspaceKeys, normalizeWorkspacePath } from '@/features/workspace-runtime/@x/mod-runtime';
import { commands } from '../../../shared/api/tauri/bindings';
import { toast, useToastStore } from '@/shared/ui/toast';
import { publishRuntimeDescriptor } from '@/shared/lib/queryRefresh';
import { applyRuntimeEffects } from '@/features/workspace-runtime/@x/mod-runtime';
import {
  buildRuntimeMutationDescriptor,
  buildWorkspacePathRewritesDescriptor,
  markPatchedToggleRewritesHandled,
  patchExplorerPagesForToggleRewrites,
} from '@/features/workspace-runtime/@x/mod-runtime';
import { formatAppError } from '../../../shared/lib/appError';
import {
  openBulkFileLockErrorDialog,
  openBulkFileInUseRetryDialog,
} from '@/features/workspace-runtime/@x/mod-runtime';
import {
  ensureWorkspaceProjectionListener,
  nextWorkspaceIntentRevision,
  scheduleWorkspaceSwitchRefresh,
} from '@/features/workspace-runtime/@x/mod-runtime';
import {
  collectionReferenceImpactRefreshEvents,
  notifyCollectionReferenceImpact,
} from '@/features/workspace-runtime/@x/mod-runtime';
import {
  formatBulkCancelledMessage,
  formatBulkFailureMessage,
  formatBulkSuccessMessage,
} from '../../../shared/lib/hooks/bulkToastMessages';
import { notifyCommittedMutationSyncWarning } from '../../../shared/lib/committedMutationWarning';
import { useAppStore } from '@/app/store';

function isActiveGame(gameId: string): boolean {
  return useAppStore.getState().activeGameId === gameId;
}

type WorkspaceExplorerPages = InfiniteData<WorkspaceExplorerPage, string | null>;

interface BulkFavoriteContext {
  revision: number;
  pathKeys: string[];
  previousFavorites: Map<string, boolean>;
  optimisticToastId: string;
}

let nextFavoriteMutationRevision = 0;
const latestFavoriteMutationByPath = new Map<string, number>();
const favoriteToastByPath = new Map<string, string>();
const inFlightBulkToggleKeys = new Set<string>();

function favoritePathKey(path: string): string {
  return normalizeWorkspacePath(path).toLowerCase();
}

function favoriteIntentPathKey(gameId: string, path: string): string {
  return `${gameId}:${favoritePathKey(path)}`;
}

function explorerPagesFilter(gameId: string) {
  return {
    queryKey: [...workspaceKeys.all, 'explorer-page'] as const,
    predicate: (query: { queryKey: readonly unknown[] }) => {
      const explorerQuery = query.queryKey[3] as WorkspaceExplorerQuery | null | undefined;
      return explorerQuery?.game_id === gameId;
    },
  };
}

function updateFavoritePages(
  pages: WorkspaceExplorerPages | undefined,
  updateFavorite: (path: string, currentFavorite: boolean) => boolean | undefined,
): WorkspaceExplorerPages | undefined {
  if (!pages) {
    return pages;
  }

  return {
    ...pages,
    pages: pages.pages.map((page) => ({
      ...page,
      items: page.items.map((folder) => {
        const favorite = updateFavorite(folder.path, folder.is_favorite);
        return favorite === undefined || favorite === folder.is_favorite
          ? folder
          : { ...folder, is_favorite: favorite };
      }),
    })),
  };
}

/** Hook to bulk toggle mods. */
export function useBulkToggle() {
  const queryClient = useQueryClient();

  const mutation = useMutation({
    // Bulk toggle is an explicit runtime switch path.
    // Global runtime refresh comes from one final publish, not per-item ad-hoc invalidation.
    mutationFn: async (params: {
      gameId: string;
      paths: string[];
      enable: boolean;
      recoveryIds?: string[];
    }) => {
      const keys = params.paths.map((path) => favoriteIntentPathKey(params.gameId, path));
      if (keys.some((key) => inFlightBulkToggleKeys.has(key))) {
        throw new Error('A toggle operation for one or more selected mods is already in progress.');
      }
      for (const key of keys) {
        inFlightBulkToggleKeys.add(key);
      }
      try {
        await ensureWorkspaceProjectionListener();
        return await commands.bulkToggleMods(
          params.gameId,
          params.paths,
          params.enable,
          `toggle-${crypto.randomUUID()}`,
          nextWorkspaceIntentRevision(),
          null,
          params.recoveryIds ?? null,
        );
      } finally {
        for (const key of keys) {
          inFlightBulkToggleKeys.delete(key);
        }
      }
    },

    onSuccess: (result, variables) => {
      const currentGame = isActiveGame(variables.gameId);
      if (currentGame) {
        const descriptor = buildRuntimeMutationDescriptor(
          'folderSwitch',
          collectionReferenceImpactRefreshEvents(result.collection_impact),
        );
        // No thumbnail drop: applyRuntimeEffects migrates cached thumbnails across
        // path rewrites, avoiding pointless regeneration per mod.
        applyRuntimeEffects(
          queryClient,
          buildWorkspacePathRewritesDescriptor(result.path_rewrites, []),
        );
        const patchedExplorerPages =
          result.path_rewrites.length > 0
            ? patchExplorerPagesForToggleRewrites(queryClient, result.path_rewrites)
            : false;
        if (patchedExplorerPages) {
          markPatchedToggleRewritesHandled(variables.gameId, result.path_rewrites);
        }
        void scheduleWorkspaceSwitchRefresh(queryClient, {
          gameId: variables.gameId,
          sourceEpoch:
            'source_epoch' in result && typeof result.source_epoch === 'string'
              ? result.source_epoch
              : undefined,
          diskRevision: typeof result.disk_revision === 'number' ? result.disk_revision : null,
          affectedPaths: result.success,
          descriptor,
          skipExplorerPages: patchedExplorerPages,
        }).catch((error: unknown) => {
          console.error('[BulkToggle] Background cache refresh failed:', error);
        });
      }

      if (!currentGame) {
        return;
      }
      if (result.success.length > 0) {
        const action = variables.enable ? 'enabled' : 'disabled';
        toast.success(formatBulkSuccessMessage(result.success, action));
      }
      if (result.collection_impact) notifyCollectionReferenceImpact(result.collection_impact);
      if (result.failures.length > 0) {
        toast.error(formatBulkFailureMessage(result.failures, 'toggle'));
        openBulkFileInUseRetryDialog(result, variables, mutation.mutateAsync);
      }
      if (result.cancelled) {
        toast.info(formatBulkCancelledMessage(result));
      }
      notifyCommittedMutationSyncWarning(result);
    },
    onError: (error, variables) => {
      if (!isActiveGame(variables.gameId)) {
        return;
      }
      if (openBulkFileLockErrorDialog(error, variables, mutation.mutateAsync)) {
        return;
      }
      toast.error(formatAppError(error));
    },
  });

  return mutation;
}

/** Hook to bulk toggle favorite with targeted cache update. */
export function useBulkFavorite() {
  const queryClient = useQueryClient();

  return useMutation({
    scope: { id: 'bulk-favorite' },
    mutationFn: (params: { gameId: string; folderPaths: string[]; favorite: boolean }) =>
      commands.bulkToggleFavorite(params.gameId, params.folderPaths, params.favorite),
    onMutate: async (variables): Promise<BulkFavoriteContext | undefined> => {
      if (!isActiveGame(variables.gameId)) {
        return undefined;
      }

      const filter = explorerPagesFilter(variables.gameId);
      const cancellation = queryClient.cancelQueries(filter);
      const revision = ++nextFavoriteMutationRevision;
      const pathKeys = variables.folderPaths.map((path) =>
        favoriteIntentPathKey(variables.gameId, path),
      );
      for (const pathKey of pathKeys) {
        latestFavoriteMutationByPath.set(pathKey, revision);
      }
      const previousPages = queryClient.getQueriesData<WorkspaceExplorerPages>(filter);
      const targetPaths = new Set(variables.folderPaths.map(favoritePathKey));
      const previousFavorites = new Map<string, boolean>();

      for (const [, pages] of previousPages) {
        for (const page of pages?.pages ?? []) {
          for (const folder of page.items) {
            const path = favoritePathKey(folder.path);
            if (targetPaths.has(path)) {
              previousFavorites.set(path, folder.is_favorite);
            }
          }
        }
      }

      queryClient.setQueriesData<WorkspaceExplorerPages>(filter, (pages) =>
        updateFavoritePages(pages, (path) =>
          targetPaths.has(favoritePathKey(path)) ? variables.favorite : undefined,
        ),
      );
      const previousToastIds = new Set(
        pathKeys.flatMap((pathKey) => {
          const toastId = favoriteToastByPath.get(pathKey);
          return toastId ? [toastId] : [];
        }),
      );
      for (const toastId of previousToastIds) {
        useToastStore.getState().removeToast(toastId);
      }
      const action = variables.favorite ? 'favorited' : 'unfavorited';
      const optimisticToastId = toast.success(
        formatBulkSuccessMessage(variables.folderPaths, action),
      );
      for (const pathKey of pathKeys) {
        favoriteToastByPath.set(pathKey, optimisticToastId);
      }
      await cancellation;

      return { revision, pathKeys, previousFavorites, optimisticToastId };
    },
    onError: async (error, variables, context) => {
      if (!context || !isActiveGame(variables.gameId)) {
        return;
      }

      const currentPathKeys = new Set(
        context.pathKeys.filter(
          (pathKey) => latestFavoriteMutationByPath.get(pathKey) === context.revision,
        ),
      );
      const rollbackPaths = new Set(
        variables.folderPaths
          .filter((path) => currentPathKeys.has(favoriteIntentPathKey(variables.gameId, path)))
          .map(favoritePathKey),
      );
      if (rollbackPaths.size === 0) {
        return;
      }
      const filter = explorerPagesFilter(variables.gameId);
      queryClient.setQueriesData<WorkspaceExplorerPages>(filter, (pages) =>
        updateFavoritePages(pages, (path) =>
          rollbackPaths.has(favoritePathKey(path))
            ? context.previousFavorites.get(favoritePathKey(path))
            : undefined,
        ),
      );
      if (
        context.pathKeys.some(
          (pathKey) => favoriteToastByPath.get(pathKey) === context.optimisticToastId,
        )
      ) {
        useToastStore.getState().removeToast(context.optimisticToastId);
      }
      toast.error(formatAppError(error));
      await publishRuntimeDescriptor(
        queryClient,
        buildRuntimeMutationDescriptor('folderMetadataPreview'),
        'active',
        { skipExplorerPages: true },
      );
    },
    onSuccess: async (result, variables, context) => {
      if (!isActiveGame(variables.gameId) || !context) {
        return;
      }

      const currentPathKeys = new Set(
        context.pathKeys.filter(
          (pathKey) => latestFavoriteMutationByPath.get(pathKey) === context.revision,
        ),
      );
      const currentFailures = result.failures.filter(({ path }) =>
        currentPathKeys.has(favoriteIntentPathKey(variables.gameId, path)),
      );
      const failedPaths = new Set(currentFailures.map(({ path }) => favoritePathKey(path)));
      if (failedPaths.size > 0) {
        queryClient.setQueriesData<WorkspaceExplorerPages>(
          explorerPagesFilter(variables.gameId),
          (pages) =>
            updateFavoritePages(pages, (path) =>
              failedPaths.has(favoritePathKey(path))
                ? context.previousFavorites.get(favoritePathKey(path))
                : undefined,
            ),
        );
        if (
          context.pathKeys.some(
            (pathKey) => favoriteToastByPath.get(pathKey) === context.optimisticToastId,
          )
        ) {
          useToastStore.getState().removeToast(context.optimisticToastId);
        }
        const successfulCurrentPaths = result.success.filter((path) =>
          currentPathKeys.has(favoriteIntentPathKey(variables.gameId, path)),
        );
        if (successfulCurrentPaths.length > 0) {
          toast.success(
            formatBulkSuccessMessage(
              successfulCurrentPaths,
              variables.favorite ? 'favorited' : 'unfavorited',
            ),
          );
        }
        toast.error(formatBulkFailureMessage(currentFailures, 'favorite'));
      }

      notifyCommittedMutationSyncWarning(result);
      await publishRuntimeDescriptor(
        queryClient,
        buildRuntimeMutationDescriptor('folderMetadataPreview'),
        'active',
        { skipExplorerPages: true },
      );
    },
    onSettled: (_result, _error, _variables, context) => {
      if (!context) {
        return;
      }
      for (const pathKey of context.pathKeys) {
        if (latestFavoriteMutationByPath.get(pathKey) === context.revision) {
          latestFavoriteMutationByPath.delete(pathKey);
        }
        if (favoriteToastByPath.get(pathKey) === context.optimisticToastId) {
          favoriteToastByPath.delete(pathKey);
        }
      }
    },
  });
}
