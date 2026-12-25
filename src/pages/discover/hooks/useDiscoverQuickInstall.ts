import { useRef, useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import type { ObjectSummary } from '@/entities/game-object';
import type {
  CanonicalClassificationCatalogEntry,
  DiscoverModSummaryDto,
} from '@/shared/api/tauri/bindings';
import { commands } from '@/shared/api/tauri/bindings';
import { toast } from '@/shared/ui/toast';
import { DISCOVER_DETAIL_STALE_TIME, useDiscoverDownloadMutation } from './useDiscoverData';
import { useDiscoverInstallStore } from '../model/useDiscoverInstallStore';
import { buildDiscoverDownloadRequest } from '../utils/buildDiscoverDownloadRequest';
import { resolveTargetRecommendation } from '../utils/recommendTargetObject';

interface UseDiscoverQuickInstallOptions {
  gameId: string | null;
  objects: ObjectSummary[];
  catalogEntries: CanonicalClassificationCatalogEntry[];
  onFallbackToDetail: (mod: DiscoverModSummaryDto) => void;
}

export function useDiscoverQuickInstall({
  gameId,
  objects,
  catalogEntries,
  onFallbackToDetail,
}: UseDiscoverQuickInstallOptions) {
  const { t } = useTranslation('discover');
  const queryClient = useQueryClient();
  const downloadMutation = useDiscoverDownloadMutation(gameId);
  const trackDownload = useDiscoverInstallStore((s) => s.trackDownload);
  const [quickInstallingModId, setQuickInstallingModId] = useState<number | null>(null);
  const [isBatchInstalling, setIsBatchInstalling] = useState(false);
  const inFlightBatchRef = useRef(false);

  const tryQueueSingleFileMod = async (modId: number): Promise<'queued' | 'skipped'> => {
    if (!gameId) return 'skipped';
    const detail = await queryClient.fetchQuery({
      queryKey: ['discover-mod-detail', modId],
      staleTime: DISCOVER_DETAIL_STALE_TIME,
      queryFn: async () => commands.discoverGetModDetail(modId),
    });
    const files = detail?.files ?? [];
    if (files.length !== 1 || files[0].contains_exe) {
      return 'skipped';
    }
    const file = files[0];
    const match = resolveTargetRecommendation(
      {
        name: detail.name,
        category_name: detail.category_name,
        subcategory_name: detail.subcategory_name,
        mapped_category: detail.mapped_category,
        tags: detail.tags,
        file_names: [file.file_name],
        description_html: detail.description_html,
        description_lines: detail.description_lines,
      },
      objects,
      catalogEntries,
    );
    const chosenObj = match?.kind === 'object' ? (match.object ?? null) : null;
    const queued = await downloadMutation.mutateAsync(
      buildDiscoverDownloadRequest({
        gameId,
        mod: detail,
        file,
        preferredObjectId: chosenObj?.id ?? null,
      }),
    );
    if (queued?.id) {
      trackDownload({
        downloadId: queued.id,
        gameId,
        modName: detail.name,
        fileName: file.file_name,
        action: 'install',
        targetObjectId: chosenObj?.id ?? null,
        targetObjectName: chosenObj?.name ?? null,
        targetObjectFolderPath: chosenObj?.folder_path ?? null,
        catalogEntryKey: match?.kind === 'catalog' ? (match.catalogEntry?.entryKey ?? null) : null,
        catalogName: match?.kind === 'catalog' ? (match.catalogEntry?.name ?? null) : null,
        preConfirmedExclusive: false,
      });
    }
    return 'queued';
  };

  const handleQuickInstall = async (mod: DiscoverModSummaryDto) => {
    if (!gameId || quickInstallingModId !== null) return;
    setQuickInstallingModId(mod.id);
    try {
      const outcome = await tryQueueSingleFileMod(mod.id);
      if (outcome === 'skipped') {
        onFallbackToDetail(mod);
        return;
      }
      toast.success(t('detail.queued_toast', { name: mod.name }));
    } catch {
      onFallbackToDetail(mod);
    } finally {
      setQuickInstallingModId(null);
    }
  };

  const handleQuickInstallBatch = async (modIds: number[]) => {
    if (!gameId || modIds.length === 0 || inFlightBatchRef.current) return;
    inFlightBatchRef.current = true;
    setIsBatchInstalling(true);
    try {
      let queuedCount = 0;
      let skippedCount = 0;
      for (const modId of modIds) {
        try {
          const outcome = await tryQueueSingleFileMod(modId);
          if (outcome === 'queued') queuedCount += 1;
          else skippedCount += 1;
        } catch {
          skippedCount += 1;
        }
      }
      if (queuedCount > 0) {
        toast.success(
          t('detail.queued_toast', {
            name: `${queuedCount} mod(s)${skippedCount > 0 ? `, ${skippedCount} skipped` : ''}`,
          }),
        );
      } else if (skippedCount > 0) {
        toast.info(t('detail.no_files'));
      }
    } finally {
      inFlightBatchRef.current = false;
      setIsBatchInstalling(false);
    }
  };

  return { quickInstallingModId, isBatchInstalling, handleQuickInstall, handleQuickInstallBatch };
}
