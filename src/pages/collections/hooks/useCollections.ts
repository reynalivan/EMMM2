/**
 * v2 Collection hooks — Query + Mutation hooks for the greenfield collection system.
 *
 * Replaces: useCollections, useCollectionRuntimePreview, useCreateCollection,
 *           useSaveCurrentAsCollection, useSaveSnapshotCollectionAsNamed,
 *           useUpdateCollection, useDeleteCollection, useApplyCollection.
 *
 * Collection queries are game-scoped presets. Safe/unsafe is metadata on
 * each collection, not a runtime cache dimension.
 */

import { useMutation, useQuery, useQueryClient, type QueryClient } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import { useAppStore } from '@/app/store';
import { toast } from '@/shared/ui/toast';
import { collectionKeys } from '@/entities/collection';
import { commands, type CollectionSwapLockMode } from '../../../shared/api/tauri/bindings';
import { extractMissingModsPayload, formatAppError } from '../../../shared/lib/appError';
import {
  cancelRuntimeDescriptorQueries,
  publishRuntimeDescriptor,
} from '@/shared/lib/queryRefresh';
import {
  buildRuntimeMutationDescriptor,
  buildWorkspacePathRewritesDescriptor,
  notifyFolderConflictMutationError,
} from '@/features/workspace-runtime';
import { mergeRuntimeEffectDescriptors } from '@/features/workspace-runtime';
import { applyRuntimeEffects } from '@/features/workspace-runtime';
import { openFileInUseRetryDialog } from '@/features/workspace-runtime';
import type { RuntimeEffectDescriptor } from '../../../shared/lib/runtimeEffects';
import { notifyCommittedMutationSyncWarning } from '../../../shared/lib/committedMutationWarning';
import type {
  CollectionSummary,
  CollectionPreview,
  ApplyPreview,
  ApplyResult,
  ApplyProgressSnapshot,
} from '@/entities/collection';
import type { CollectionSaveMode } from '../types';

/**
 * Every collection mutation refreshes through the runtime bus, so the refreshed
 * key set lives in the descriptor table and nowhere else. `collectionsChanged`
 * already invalidates the whole `collectionKeys.all` prefix — list, preview and
 * apply-preview included.
 */
async function publishCollectionMutation(
  queryClient: QueryClient,
  descriptor: RuntimeEffectDescriptor,
): Promise<void> {
  await cancelRuntimeDescriptorQueries(queryClient, descriptor);
  applyRuntimeEffects(queryClient, descriptor);
  await publishRuntimeDescriptor(queryClient, descriptor, 'active');
}

function toastMutationError(err: unknown): void {
  toast.error(formatAppError(err));
}

function isSameActiveGame(gameId: string): boolean {
  return useAppStore.getState().activeGameId === gameId;
}

// ── Query Hooks ────────────────────────────────────────────────────────────

/** List all named collection presets for the current game. */
export function useCollections(gameId: string | null, options?: { enabled?: boolean }) {
  const enabled = options?.enabled ?? true;
  return useQuery<CollectionSummary[]>({
    queryKey: collectionKeys.list(gameId ?? ''),
    queryFn: () => commands.listCollections(gameId ?? ''),
    enabled: Boolean(gameId) && enabled,
    staleTime: 10_000,
  });
}

/** Get detailed preview for a specific collection. */
export function useCollectionPreview(collectionId: string | null, gameId: string | null) {
  return useQuery<CollectionPreview>({
    queryKey: [...collectionKeys.preview(collectionId ?? ''), gameId],
    queryFn: () => commands.getCollectionPreview(collectionId ?? '', gameId ?? ''),
    enabled: !!collectionId && !!gameId,
    staleTime: 30_000,
  });
}

/** Get before/after preview for applying a collection. */
export function useApplyCollectionPreview(gameId: string | null, collectionId: string | null) {
  return useQuery<ApplyPreview>({
    queryKey: [...collectionKeys.previewApply(collectionId ?? ''), gameId ?? ''],
    queryFn: () => commands.previewApplyCollection(gameId ?? '', collectionId ?? ''),
    enabled: !!gameId && !!collectionId,
    // Don't cache this long, we want fresh disk state when viewing the modal
    staleTime: 0,
  });
}

// ── Mutation Hooks ─────────────────────────────────────────────────────────

/** Create a new named collection. */
export function useCreateCollection() {
  const queryClient = useQueryClient();
  const { t } = useTranslation('collections');

  return useMutation({
    mutationFn: ({
      gameId,
      name,
      saveMode,
      sourceCollectionId,
    }: {
      gameId: string;
      name: string;
      saveMode?: CollectionSaveMode;
      sourceCollectionId?: string | null;
    }) => commands.createCollection(gameId, name, saveMode ?? null, sourceCollectionId ?? null),

    onSuccess: async (result: CollectionSummary, variables) => {
      if (!isSameActiveGame(variables.gameId)) return;
      await publishCollectionMutation(
        queryClient,
        buildRuntimeMutationDescriptor('collectionsCatalog'),
      );
      toast.success(t('toast.created', { name: result.name }));
    },

    onError: toastMutationError,
  });
}

export function useApplyProgress(gameId: string | null, enabled: boolean) {
  return useQuery<ApplyProgressSnapshot | null>({
    queryKey: collectionKeys.applyProgress(gameId ?? ''),
    queryFn: () => commands.getApplyProgress(gameId ?? ''),
    enabled: !!gameId && enabled,
    staleTime: 0,
    refetchInterval: (query) => {
      if (query.state.status === 'error') {
        return false;
      }
      const snapshot = query.state.data;
      if (!snapshot) {
        return query.state.dataUpdateCount >= 10 ? false : 300;
      }

      if (snapshot.phase === 'done' || snapshot.phase === 'failed') {
        return false;
      }

      return 300;
    },
  });
}

/** Update an existing collection (rename). */
export function useUpdateCollection() {
  const queryClient = useQueryClient();
  const { t } = useTranslation('collections');

  return useMutation({
    mutationFn: ({
      gameId,
      id,
      name,
      syncIniPreferences,
      swaplockMode,
    }: {
      gameId: string;
      id: string;
      name?: string;
      syncIniPreferences?: boolean | null;
      swaplockMode?: CollectionSwapLockMode | null;
    }) =>
      commands.updateCollection(
        gameId,
        id,
        name ?? null,
        syncIniPreferences ?? null,
        swaplockMode ?? null,
      ),

    onSuccess: async (result: CollectionSummary, variables) => {
      if (!isSameActiveGame(variables.gameId)) return;
      await publishCollectionMutation(
        queryClient,
        buildRuntimeMutationDescriptor('collectionsOnly'),
      );
      toast.success(t('toast.updated', { name: result.name }));
    },

    onError: toastMutationError,
  });
}

export function useSetCollectionLocked() {
  const queryClient = useQueryClient();
  const { t } = useTranslation('collections');
  return useMutation({
    mutationFn: ({
      gameId,
      collectionId,
      isLocked,
    }: {
      gameId: string;
      collectionId: string;
      isLocked: boolean;
    }) => commands.setCollectionLocked(gameId, collectionId, isLocked),
    onSuccess: async (result: CollectionSummary, variables) => {
      if (!isSameActiveGame(variables.gameId)) return;
      await publishCollectionMutation(
        queryClient,
        buildRuntimeMutationDescriptor('collectionsOnly'),
      );
      toast.success(
        result.is_locked
          ? t('preview.toast_locked', 'Collection locked (read-only)')
          : t('preview.toast_unlocked', 'Collection unlocked'),
      );
    },
    onError: toastMutationError,
  });
}

export function useReplaceCollectionModMember() {
  const queryClient = useQueryClient();
  const { t } = useTranslation('collections');
  return useMutation({
    mutationFn: ({
      gameId,
      collectionId,
      oldModPath,
      newModId,
    }: {
      gameId: string;
      collectionId: string;
      oldModPath: string;
      newModId: string;
    }) => commands.replaceCollectionModMember(gameId, collectionId, oldModPath, newModId),
    onSuccess: async (_result: CollectionSummary, variables) => {
      if (!isSameActiveGame(variables.gameId)) return;
      await publishCollectionMutation(
        queryClient,
        buildRuntimeMutationDescriptor('collectionsState'),
      );
      toast.success(t('preview.toast_replaced_member', 'Replaced missing mod in collection'));
    },
    onError: toastMutationError,
  });
}

/** Replace an existing named collection with the current live runtime state. */
export function useReplaceCollectionWithCurrentState() {
  const queryClient = useQueryClient();
  const { t } = useTranslation('collections');

  return useMutation({
    scope: { id: 'collection-write' },
    mutationFn: ({ gameId, collectionId }: { gameId: string; collectionId: string }) =>
      commands.replaceCollectionWithCurrentState(gameId, collectionId),

    onSuccess: async (result: CollectionSummary, variables) => {
      if (!isSameActiveGame(variables.gameId)) return;
      await publishCollectionMutation(
        queryClient,
        buildRuntimeMutationDescriptor('collectionsState'),
      );
      toast.success(t('toast.updated', { name: result.name }));
    },

    onError: toastMutationError,
  });
}

export function useSaveCollectionChanges() {
  const queryClient = useQueryClient();
  const { t } = useTranslation('collections');

  return useMutation({
    scope: { id: 'collection-write' },
    mutationFn: ({
      gameId,
      collectionId,
      confirmRemoveMissing,
    }: {
      gameId: string;
      collectionId: string;
      confirmRemoveMissing: boolean;
    }) => commands.saveCollectionChanges(gameId, collectionId, confirmRemoveMissing),
    onSuccess: async (result: CollectionSummary, variables) => {
      if (!isSameActiveGame(variables.gameId)) return;
      await publishCollectionMutation(
        queryClient,
        buildRuntimeMutationDescriptor('collectionsState'),
      );
      toast.success(t('toast.updated', { name: result.name }));
    },
    onError: (error: unknown) => {
      if (!extractMissingModsPayload(error)) toastMutationError(error);
    },
  });
}

export function useRestoreLastChanges() {
  const queryClient = useQueryClient();
  const { t } = useTranslation('collections');
  return useMutation({
    scope: { id: 'collection-write' },
    mutationFn: (gameId: string) => commands.restoreLastChanges(gameId),
    onSuccess: async (result: ApplyResult, gameId) => {
      if (!isSameActiveGame(gameId)) return;
      notifyCommittedMutationSyncWarning(result);
      await publishCollectionMutation(
        queryClient,
        mergeRuntimeEffectDescriptors(
          buildRuntimeMutationDescriptor('collectionsState'),
          buildWorkspacePathRewritesDescriptor(result.runtime_path_rewrites ?? [], []),
        ),
      );
      toast.success(t('last_changes.restored', 'Last changes restored'));
    },
    onError: toastMutationError,
  });
}

export function useClearLastChanges() {
  const queryClient = useQueryClient();
  const { t } = useTranslation('collections');
  return useMutation({
    mutationFn: (gameId: string) => commands.clearLastChanges(gameId),
    onSuccess: async (_, gameId) => {
      if (!isSameActiveGame(gameId)) return;
      await publishCollectionMutation(
        queryClient,
        buildRuntimeMutationDescriptor('collectionsState'),
      );
      toast.success(t('last_changes.cleared', 'Last changes cleared'));
    },
    onError: toastMutationError,
  });
}

/** Delete a collection. */
export function useDeleteCollection() {
  const queryClient = useQueryClient();
  const { t } = useTranslation('collections');

  return useMutation({
    mutationFn: ({ gameId, id }: { gameId: string; id: string }) =>
      commands.deleteCollection(gameId, id),

    onSuccess: async (_, variables) => {
      if (!isSameActiveGame(variables.gameId)) return;
      await publishCollectionMutation(
        queryClient,
        buildRuntimeMutationDescriptor('collectionsCatalog'),
      );
      toast.success(t('toast.deleted'));
    },

    onError: toastMutationError,
  });
}

/** Apply a collection (enable/disable mods to match the snapshot). */
export function useApplyCollection() {
  const queryClient = useQueryClient();
  const { t } = useTranslation('collections');

  const mutation = useMutation({
    scope: { id: 'collection-write' },
    mutationFn: ({
      gameId,
      collectionId,
      ignoreMissing,
      recoveryId,
    }: {
      gameId: string;
      collectionId: string;
      ignoreMissing?: boolean;
      recoveryId?: string;
    }) =>
      commands.applyCollection(gameId, collectionId, ignoreMissing ?? false, recoveryId ?? null),

    onSuccess: async (result: ApplyResult, variables) => {
      if (!isSameActiveGame(variables.gameId)) return;
      notifyCommittedMutationSyncWarning(result);
      await publishCollectionMutation(
        queryClient,
        mergeRuntimeEffectDescriptors(
          buildRuntimeMutationDescriptor('collectionsState'),
          buildWorkspacePathRewritesDescriptor(result.runtime_path_rewrites ?? [], []),
        ),
      );

      const total = result.mods_enabled + result.mods_disabled;
      toast.success(
        result.final_state_name
          ? t('toast.applied_with_state', { count: total, name: result.final_state_name })
          : t('toast.applied', { count: total }),
      );

      // Moving folders cannot tell a running game to re-read them, and the
      // reload keystroke only lands if the game has focus — which it does not
      // while the user is clicking here. So name the key instead of replaying
      // it. Best-effort: a missing d3dx.ini is not worth failing the apply.
      if (total > 0) {
        const reloadKey = await commands.getReloadKey().catch(() => null);
        if (reloadKey && isSameActiveGame(variables.gameId)) {
          toast.info(t('toast.reload_hint', { key: reloadKey }));
        }
      }
    },

    onError: (err: unknown, variables) => {
      if (openFileInUseRetryDialog(err, variables, mutation.mutateAsync)) {
        return;
      }

      if (extractMissingModsPayload(err)) {
        return;
      }

      if (notifyFolderConflictMutationError(err, variables.gameId)) {
        return;
      }

      toastMutationError(err);
    },
  });

  return mutation;
}
