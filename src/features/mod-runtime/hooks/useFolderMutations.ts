/**
 * useFolderMutations — Non-core mutation hooks for mod folders.
 *
 * Owner surface for trash, metadata, import, and advanced folder hooks.
 * Multi-selection actions live in `useBulkModMutations`.
 */

import { useQuery, useMutation, useQueryClient } from '@tanstack/react-query';
import { commands, sparse } from '@/shared/api/tauri/bindings';
import { useActiveGame } from '@/entities/game';
import { folderThumbnailInvalidationKeys } from '@/entities/mod';
import { publishQueryScopes, publishRuntimeDescriptor } from '@/shared/lib/queryRefresh';
import { applyRuntimeEffects } from '@/features/workspace-runtime/@x/mod-runtime';
import {
  buildQueryInvalidationDescriptor,
  buildRuntimeMutationDescriptor,
} from '@/features/workspace-runtime/@x/mod-runtime';
import { ModInfoUpdate } from '@/entities/game-object';
import { ConflictInfo } from '@/entities/workspace';
import { useAppStore } from '@/app/store';
import { formatAppError } from '@/shared/lib/appError';
import { toast } from '@/shared/ui/toast';
import { applyRuntimePathInvalidationMutationResult } from '@/features/workspace-runtime/@x/mod-runtime';
import { notifyCommittedMutationSyncWarning } from '@/shared/lib/committedMutationWarning';

const activeModConflictKeys = {
  all: ['conflicts'] as const,
  conflicts: (gameId: string | undefined) => [...activeModConflictKeys.all, gameId] as const,
  ignoredGroups: (gameId: string | undefined) =>
    [...activeModConflictKeys.all, 'ignored-groups', gameId] as const,
};

function isSameActiveGame(gameId: string, startedActiveGameId?: string | null): boolean {
  const current = useAppStore.getState().activeGameId;
  return current === gameId || (current === null && startedActiveGameId == null);
}

// ── Trash ───────────────────────────────────────────────────────

/** Query key for trash listing. */
// ── Metadata Mutations ──────────────────────────────────────────

/** Hook to update a mod's category (object type). */
export function useUpdateModCategory() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: (params: { gameId: string; folderPath: string; category: string }) =>
      commands.setModCategory(params.gameId, params.folderPath, params.category),
    onMutate: () => ({ startedActiveGameId: useAppStore.getState().activeGameId }),
    onSuccess: (_data, variables, context) => {
      if (!isSameActiveGame(variables.gameId, context?.startedActiveGameId)) {
        return;
      }
      void publishRuntimeDescriptor(
        queryClient,
        buildRuntimeMutationDescriptor('folderMetadataPreview'),
        'active',
      );
    },
  });
}

/** Hook to update a mod's thumbnail. */
export function useUpdateModThumbnail() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: (params: { gameId: string; folderPath: string; sourcePath: string }) =>
      commands.updateModThumbnail(params.gameId, params.folderPath, params.sourcePath),
    onMutate: () => ({ startedActiveGameId: useAppStore.getState().activeGameId }),
    onSuccess: async (_data, variables, context) => {
      if (!isSameActiveGame(variables.gameId, context?.startedActiveGameId)) {
        return;
      }
      const descriptor = buildQueryInvalidationDescriptor(
        [...folderThumbnailInvalidationKeys(variables.folderPath, variables.gameId)],
        [],
      );
      applyRuntimeEffects(queryClient, descriptor);
    },
  });
}

/** Hook to import a remote HTTPS image URL as a mod preview/cover. */
export function useImportModPreviewFromUrl() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: (params: {
      gameId: string;
      folderPath: string;
      objectName: string;
      imageUrl: string;
    }) =>
      commands.importModPreviewFromUrl(
        params.gameId,
        params.folderPath,
        params.objectName,
        params.imageUrl,
      ),
    onMutate: () => ({ startedActiveGameId: useAppStore.getState().activeGameId }),
    onSuccess: async (_data, variables, context) => {
      if (!isSameActiveGame(variables.gameId, context?.startedActiveGameId)) {
        return;
      }
      const descriptor = buildQueryInvalidationDescriptor(
        [...folderThumbnailInvalidationKeys(variables.folderPath, variables.gameId)],
        [],
      );
      applyRuntimeEffects(queryClient, descriptor);
      void publishQueryScopes(queryClient, ['previewDetails', 'workspaceViewModel'], 'active');
    },
  });
}

/** Hook to toggle a mod's safe classification. */
export function useToggleModSafe() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: (params: { gameId: string; folderPath: string; safe: boolean }) =>
      commands.toggleModSafe(params.gameId, params.folderPath, params.safe),
    onMutate: () => ({ startedActiveGameId: useAppStore.getState().activeGameId }),
    onSuccess: async (result, variables, context) => {
      if (!isSameActiveGame(variables.gameId, context?.startedActiveGameId)) {
        return;
      }
      // If it was selected, clear the selection pane as well
      const appStore = useAppStore.getState();
      if (appStore.gridSelection?.has(variables.folderPath)) {
        appStore.clearGridSelection();
      }

      await applyRuntimePathInvalidationMutationResult(
        queryClient,
        [variables.folderPath],
        'safetyClassification',
        'active',
      );
      notifyCommittedMutationSyncWarning(result);
    },
    onError: (error, variables, context) => {
      if (!isSameActiveGame(variables.gameId, context?.startedActiveGameId)) {
        return;
      }
      toast.error(formatAppError(error));
    },
  });
}

/** Hook to delete a mod's thumbnail file. */
export function useDeleteModThumbnail() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: async (params: { gameId: string; folderPath: string }) => {
      await commands.deleteModThumbnail(params.gameId, params.folderPath);
    },
    onMutate: () => ({ startedActiveGameId: useAppStore.getState().activeGameId }),
    onSuccess: async (_data, variables, context) => {
      if (!isSameActiveGame(variables.gameId, context?.startedActiveGameId)) {
        return;
      }
      const descriptor = buildQueryInvalidationDescriptor(
        [...folderThumbnailInvalidationKeys(variables.folderPath, variables.gameId)],
        [],
      );
      applyRuntimeEffects(queryClient, descriptor);
    },
  });
}

/** Hook to paste a thumbnail from clipboard bytes. */
export function usePasteThumbnail() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: (params: { gameId: string; folderPath: string; imageData: number[] }) =>
      commands.pasteThumbnail(params.gameId, params.folderPath, params.imageData),
    onMutate: () => ({ startedActiveGameId: useAppStore.getState().activeGameId }),
    onSuccess: async (_data, variables, context) => {
      if (!isSameActiveGame(variables.gameId, context?.startedActiveGameId)) {
        return;
      }
      const descriptor = buildQueryInvalidationDescriptor(
        [...folderThumbnailInvalidationKeys(variables.folderPath, variables.gameId)],
        [],
      );
      applyRuntimeEffects(queryClient, descriptor);
    },
  });
}

// ── Single-Item Info ────────────────────────────────────────────

export function useUpdateModInfo() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: (params: { gameId: string; folderPath: string; update: ModInfoUpdate }) =>
      commands.updateModInfo(params.gameId, params.folderPath, sparse(params.update)),
    onMutate: () => ({ startedActiveGameId: useAppStore.getState().activeGameId }),
    onSuccess: async (_data, variables, context) => {
      if (!isSameActiveGame(variables.gameId, context?.startedActiveGameId)) {
        return;
      }
      await publishRuntimeDescriptor(
        queryClient,
        buildRuntimeMutationDescriptor('folderMetadataPreview'),
        'active',
      );
    },
  });
}

// ── Conflict queries ─────────────────────────────────────────────

/**
 * Hook to get all active conflicts for the current game.
 * Covers: US-5.7
 */
export function useActiveConflicts(options?: { enabled?: boolean }) {
  const { activeGame } = useActiveGame();
  const enabled = options?.enabled ?? true;

  return useQuery<ConflictInfo[]>({
    queryKey: activeModConflictKeys.conflicts(activeGame?.id),
    queryFn: () =>
      activeGame?.id ? commands.getActiveModConflicts(activeGame.id) : Promise.resolve([]),
    enabled: Boolean(activeGame?.id) && enabled,
    staleTime: 60_000, // Conflicts rarely change — watcher invalidates on toggle
  });
}

export function useIgnoredActiveModConflictGroupKeys(options?: { enabled?: boolean }) {
  const { activeGame } = useActiveGame();
  const enabled = options?.enabled ?? true;

  return useQuery<string[]>({
    queryKey: activeModConflictKeys.ignoredGroups(activeGame?.id),
    queryFn: () =>
      activeGame?.id
        ? commands.listIgnoredActiveModConflictGroupKeys(activeGame.id)
        : Promise.resolve([]),
    enabled: Boolean(activeGame?.id) && enabled,
    staleTime: 60_000,
  });
}

export function useSetActiveModConflictGroupsIgnored() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: (params: { gameId: string; modPathGroups: string[][]; ignored: boolean }) =>
      commands.setActiveModConflictGroupsIgnored(
        params.gameId,
        params.modPathGroups,
        params.ignored,
      ),
    onMutate: () => ({ startedActiveGameId: useAppStore.getState().activeGameId }),
    onSuccess: (_result, variables, context) => {
      if (!isSameActiveGame(variables.gameId, context?.startedActiveGameId)) {
        return;
      }
      const descriptor = buildQueryInvalidationDescriptor(
        [activeModConflictKeys.ignoredGroups(variables.gameId)],
        [],
      );
      applyRuntimeEffects(queryClient, descriptor);
    },
  });
}
