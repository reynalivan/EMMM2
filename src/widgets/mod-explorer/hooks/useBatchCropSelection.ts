import { useCallback, useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import type { WorkspaceExplorerNode } from '@/entities/workspace';
import type { BatchCropDecision, BatchCropItem } from '@/features/thumbnail-crop';
import { commands, sparse } from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { publishQueryScopes } from '@/shared/lib/queryRefresh';
import { getFileUrl } from '@/shared/lib/utils';
import { toast } from '@/shared/ui/toast';

const THUMBNAIL_RESOLVE_CONCURRENCY = 4;

interface UseBatchCropSelectionOptions {
  activeGameId: string | null;
  safeModeActive: boolean;
}

function isEligibleForBatchCrop(folder: WorkspaceExplorerNode, safeModeActive: boolean): boolean {
  if (
    folder.is_directory === false ||
    folder.display_mode === 'internal_assets' ||
    Boolean(folder.conflict_group_id)
  ) {
    return false;
  }
  if (
    safeModeActive &&
    (!folder.is_safety_classified || !folder.is_safe || folder.contains_unsafe_mods)
  ) {
    return false;
  }
  return true;
}

/**
 * Resolves cover thumbnails for selected Explorer mods and applies adjusted crops
 * sequentially with partial-failure tolerance and a single cache invalidation.
 */
export function useBatchCropSelection({
  activeGameId,
  safeModeActive,
}: UseBatchCropSelectionOptions) {
  const { t } = useTranslation(['grid']);
  const queryClient = useQueryClient();
  const [open, setOpen] = useState(false);
  const [isPreparing, setIsPreparing] = useState(false);
  const [items, setItems] = useState<BatchCropItem[]>([]);

  const close = useCallback(() => {
    setOpen(false);
    setItems([]);
  }, []);

  const openForFolders = useCallback(
    async (folders: readonly WorkspaceExplorerNode[]) => {
      if (!activeGameId || isPreparing) return;
      const eligible = folders.filter((folder) => isEligibleForBatchCrop(folder, safeModeActive));
      if (eligible.length === 0) {
        toast.info(
          t('grid:bulk.batch_crop_empty', 'No selected mods have a preview thumbnail to crop.'),
        );
        return;
      }

      setIsPreparing(true);
      try {
        const resolved: BatchCropItem[] = [];
        for (let i = 0; i < eligible.length; i += THUMBNAIL_RESOLVE_CONCURRENCY) {
          const chunk = eligible.slice(i, i + THUMBNAIL_RESOLVE_CONCURRENCY);
          const results = await Promise.all(
            chunk.map(async (folder) => {
              try {
                const rawPath = await commands.getModThumbnail(activeGameId, folder.path);
                if (!rawPath) return null;
                return {
                  id: folder.path,
                  label: folder.display_name || folder.name,
                  imageUrl: getFileUrl(rawPath),
                  targetAspectRatio: 1,
                  initialCrop: folder.thumbnail_crop ?? undefined,
                } satisfies BatchCropItem;
              } catch {
                return null;
              }
            }),
          );
          for (const entry of results) {
            if (entry) resolved.push(entry);
          }
        }

        if (resolved.length === 0) {
          toast.info(
            t('grid:bulk.batch_crop_empty', 'No selected mods have a preview thumbnail to crop.'),
          );
          return;
        }
        setItems(resolved);
        setOpen(true);
      } finally {
        setIsPreparing(false);
      }
    },
    [activeGameId, isPreparing, safeModeActive, t],
  );

  const apply = useCallback(
    async (decisions: BatchCropDecision[]) => {
      if (!activeGameId) return;
      const adjusted = decisions.filter((decision) => decision.status === 'adjusted');
      if (adjusted.length === 0) return;

      let succeeded = 0;
      let failed = 0;
      let lastError: unknown = null;

      for (const decision of adjusted) {
        try {
          await commands.updateModInfo(
            activeGameId,
            decision.id,
            sparse({ thumbnail_crop: decision.crop }),
          );
          succeeded += 1;
        } catch (error) {
          failed += 1;
          lastError = error;
        }
      }

      if (succeeded > 0) {
        void publishQueryScopes(queryClient, ['workspaceViewModel', 'folderStructure'], 'active');
      }

      if (failed > 0) {
        toast.warning(
          t('grid:bulk.batch_crop_partial', {
            succeeded,
            failed,
            error: lastError ? formatAppError(lastError) : '',
            defaultValue: `Updated ${succeeded} thumbnail crop(s); ${failed} failed.`,
          }),
        );
      } else {
        toast.success(
          t('grid:bulk.batch_crop_success', {
            count: succeeded,
            defaultValue: `Updated ${succeeded} thumbnail crop(s).`,
          }),
        );
      }
    },
    [activeGameId, queryClient, t],
  );

  return { open, isPreparing, items, openForFolders, close, apply };
}
