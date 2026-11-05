import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import type { QueryClient } from '@tanstack/react-query';
import type { ModInfoUpdate } from '@/entities/game-object';
import { detailsKeys, thumbnailKeys } from '@/entities/mod';
import { commands, sparse } from '../../../shared/api/tauri/bindings';
import { useAppStore } from '@/app/store';
import { publishQueryInvalidations, publishQueryScopes } from '@/shared/lib/queryRefresh';
import { notifyCommittedMutationSyncWarning } from '../../../shared/lib/committedMutationWarning';

export type IniReadMode = 'Structured' | 'RawFallback';

export type NewlineStyle = 'Lf' | 'CrLf';

export interface IniVariable {
  qualifier: 'global' | 'persist' | 'local' | null;
  name: string;
  value: string;
  line_idx: number;
}

export interface KeyBinding {
  section_name: string;
  key: string | null;
  back: string | null;
  key_line_idx: number | null;
  back_line_idx: number | null;
}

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
  folderPath: string;
  imagePath: string;
}

export interface ClearPreviewImagesInput {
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
    queryKey: detailsKeys.iniDocuments(normalizedPath ?? ''),
    queryFn: () => commands.readModIniDocuments(gameId, normalizedPath ?? ''),
    enabled: !!normalizedPath && !!gameId,
    staleTime: 10_000,
  });
}

export function usePreviewImages(folderPath?: string | null) {
  const normalizedPath = normalizeFolderPath(folderPath);
  const gameId = useActiveGameId();

  return useQuery({
    queryKey: detailsKeys.previewImages(normalizedPath ?? ''),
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
    onSuccess: (result, input) => {
      invalidate([detailsKeys.iniDocuments(input.folderPath), ['conflicts', gameId]]);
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
    onSuccess: (_result, input) =>
      invalidate([
        detailsKeys.previewImages(input.folderPath),
        thumbnailKeys.folder(input.folderPath, input.gameId),
      ]),
  });
}

export function useRemovePreviewImage() {
  const gameId = useActiveGameId();
  const invalidate = useDetailsInvalidator();
  return useMutation({
    mutationFn: (input: RemovePreviewImageInput) =>
      commands.removeModPreviewImage(gameId, input.folderPath, input.imagePath),
    onSuccess: (_result, input) =>
      invalidate([
        detailsKeys.previewImages(input.folderPath),
        thumbnailKeys.folder(input.folderPath, gameId),
      ]),
  });
}

export function useClearPreviewImages() {
  const gameId = useActiveGameId();
  const invalidate = useDetailsInvalidator();
  return useMutation({
    mutationFn: (input: ClearPreviewImagesInput) =>
      commands.clearModPreviewImages(gameId, input.folderPath),
    onSuccess: (_result, input) =>
      invalidate([
        detailsKeys.previewImages(input.folderPath),
        thumbnailKeys.folder(input.folderPath, gameId),
      ]),
  });
}

export function useRestorePreviewImage() {
  const gameId = useActiveGameId();
  const invalidate = useDetailsInvalidator();
  return useMutation({
    mutationFn: (input: RemovePreviewImageInput) =>
      commands.setModPreviewImageHidden(gameId, input.folderPath, input.imagePath, false),
    onSuccess: (_result, input) =>
      invalidate([
        detailsKeys.previewImages(input.folderPath),
        thumbnailKeys.folder(input.folderPath, gameId),
      ]),
  });
}

export function useUpdateModInfoDetails() {
  const gameId = useActiveGameId();
  const invalidate = useDetailsInvalidator();
  return useMutation({
    mutationFn: (input: UpdateModInfoInput) =>
      commands.updateModInfo(gameId, input.folderPath, sparse(input.update)),
    onSuccess: (_result, input) => invalidate([detailsKeys.modInfo(input.folderPath)]),
  });
}
