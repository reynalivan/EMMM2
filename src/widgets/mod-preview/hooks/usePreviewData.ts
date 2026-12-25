import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import type { QueryClient } from '@tanstack/react-query';
import type { ModInfoUpdate } from '@/entities/game-object';
import { detailsKeys, folderThumbnailInvalidationKeys, modHealthKeys } from '@/entities/mod';
import { commands, sparse } from '../../../shared/api/tauri/bindings';
import { useAppStore } from '@/app/store';
import { buildRuntimeMutationDescriptor } from '@/features/workspace-runtime';
import {
  publishQueryInvalidations,
  publishQueryScopes,
  publishRuntimeDescriptor,
} from '@/shared/lib/queryRefresh';
import { notifyCommittedMutationSyncWarning } from '../../../shared/lib/committedMutationWarning';

export interface IniLineUpdate {
  line_idx: number;
  content: string;
}

export interface WriteModIniInput {
  folderPath: string;
  fileName: string;
  expectedSourceHash: string;
  lineUpdates: IniLineUpdate[];
}

export interface SavePreviewImageInput {
  gameId: string;
  folderPath: string;
  objectName: string;
  imageData: number[];
}

export interface RemovePreviewImageInput {
  gameId?: string;
  folderPath: string;
  imagePath: string;
}

export interface ClearPreviewImagesInput {
  gameId?: string;
  folderPath: string;
}

export interface UpdateModInfoInput {
  folderPath: string;
  update: ModInfoUpdate;
}

function normalizeFolderPath(folderPath?: string | null): string | null {
  const value = folderPath?.trim();
  return value ? value : null;
}

function isSameTargetGame(gameId: string, startedActiveGameId?: string | null): boolean {
  const current = useAppStore.getState().activeGameId;
  return current === gameId || (current === null && startedActiveGameId == null);
}

/**
 * Every preview command is scoped to the active game on the Rust side. The panel
 * only ever renders mods from that game, so resolve it here instead of threading
 * `gameId` through each hook signature.
 */
function useActiveGameId(): string {
  return useAppStore((state) => state.activeGameId) ?? '';
}

/**
 * Invalidation-only refresh for the detail queries a preview mutation touches.
 * Fire-and-forget so `mutateAsync` still resolves as soon as the command does.
 */
function useDetailsInvalidator(): (queryKeys: Array<readonly unknown[]>) => void {
  const queryClient = useQueryClient();
  return (queryKeys) => {
    void publishQueryInvalidations(queryClient, queryKeys, 'active');
  };
}

function publishIniRuntimeRefresh(queryClient: QueryClient): void {
  void publishQueryScopes(queryClient, ['workspaceViewModel', 'collectionRuntime', 'conflicts']);
}

export function useModIniDocuments(folderPath?: string | null) {
  const normalizedPath = normalizeFolderPath(folderPath);
  const gameId = useActiveGameId();

  return useQuery({
    queryKey: detailsKeys.iniDocuments(normalizedPath ?? '', gameId || undefined),
    queryFn: () => commands.readModIniDocuments(gameId, normalizedPath ?? ''),
    enabled: !!normalizedPath && !!gameId,
    staleTime: 10_000,
  });
}

export function usePreviewImages(folderPath?: string | null) {
  const normalizedPath = normalizeFolderPath(folderPath);
  const gameId = useActiveGameId();

  return useQuery({
    queryKey: detailsKeys.previewImages(normalizedPath ?? '', gameId || undefined),
    queryFn: () => commands.listModPreviewImagesWithVisibility(gameId, normalizedPath ?? ''),
    enabled: !!normalizedPath && !!gameId,
    staleTime: 10_000,
  });
}

export function useWriteModIni(gameIdOverride?: string) {
  const activeGameId = useActiveGameId();
  const gameId = gameIdOverride ?? activeGameId;
  const queryClient = useQueryClient();
  const invalidate = useDetailsInvalidator();
  return useMutation({
    mutationFn: (input: WriteModIniInput) =>
      commands.writeModIni(
        gameId,
        input.folderPath,
        input.fileName,
        input.expectedSourceHash,
        input.lineUpdates,
      ),
    onMutate: () => ({
      targetGameId: gameId,
      startedActiveGameId: useAppStore.getState().activeGameId,
    }),
    onSuccess: (result, input, context) => {
      const targetGameId = context?.targetGameId ?? gameId;
      if (!gameIdOverride && !isSameTargetGame(targetGameId, context?.startedActiveGameId)) {
        return;
      }
      invalidate([
        detailsKeys.iniDocuments(input.folderPath, targetGameId),
        modHealthKeys.report(targetGameId, input.folderPath),
        ['conflicts', targetGameId],
      ]);
      publishIniRuntimeRefresh(queryClient);
      notifyCommittedMutationSyncWarning(result);
    },
  });
}

export function useSavePreviewImage() {
  const invalidate = useDetailsInvalidator();
  return useMutation({
    mutationFn: (input: SavePreviewImageInput) =>
      commands.saveModPreviewImage(
        input.gameId,
        input.folderPath,
        input.objectName,
        input.imageData,
      ),
    onMutate: () => ({ startedActiveGameId: useAppStore.getState().activeGameId }),
    onSuccess: (_result, input, context) => {
      if (!isSameTargetGame(input.gameId, context?.startedActiveGameId)) {
        return;
      }
      invalidate([...folderThumbnailInvalidationKeys(input.folderPath, input.gameId)]);
    },
  });
}

function usePreviewImageMutation<TInput extends { gameId?: string; folderPath: string }, TResult>(
  action: (targetGameId: string, input: TInput) => Promise<TResult>,
) {
  const fallbackGameId = useActiveGameId();
  const invalidate = useDetailsInvalidator();
  return useMutation({
    mutationFn: (input: TInput) => {
      const targetGameId = input.gameId ?? fallbackGameId;
      return action(targetGameId, input);
    },
    onMutate: (input) => ({
      targetGameId: input.gameId ?? fallbackGameId,
      startedActiveGameId: useAppStore.getState().activeGameId,
    }),
    onSuccess: (_result, input, context) => {
      const targetGameId = context?.targetGameId ?? input.gameId ?? fallbackGameId;
      if (!isSameTargetGame(targetGameId, context?.startedActiveGameId)) {
        return;
      }
      return invalidate([...folderThumbnailInvalidationKeys(input.folderPath, targetGameId)]);
    },
  });
}

export function useRemovePreviewImage() {
  return usePreviewImageMutation<RemovePreviewImageInput, unknown>((targetGameId, input) =>
    commands.removeModPreviewImage(targetGameId, input.folderPath, input.imagePath),
  );
}

export function useClearPreviewImages() {
  return usePreviewImageMutation<ClearPreviewImagesInput, unknown>((targetGameId, input) =>
    commands.clearModPreviewImages(targetGameId, input.folderPath),
  );
}

export function useRestorePreviewImage() {
  return usePreviewImageMutation<RemovePreviewImageInput, unknown>((targetGameId, input) =>
    commands.setModPreviewImageHidden(targetGameId, input.folderPath, input.imagePath, false),
  );
}

export function useUpdateModInfoDetails() {
  const gameId = useActiveGameId();
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (input: UpdateModInfoInput) =>
      commands.updateModInfo(gameId, input.folderPath, sparse(input.update)),
    onMutate: () => ({
      targetGameId: gameId,
      startedActiveGameId: useAppStore.getState().activeGameId,
    }),
    onSuccess: (_result, _input, context) => {
      const targetGameId = context?.targetGameId ?? gameId;
      if (!isSameTargetGame(targetGameId, context?.startedActiveGameId)) {
        return;
      }
      void publishRuntimeDescriptor(
        queryClient,
        buildRuntimeMutationDescriptor('folderMetadataPreview'),
        'active',
        { gameId: targetGameId },
      );
    },
  });
}
