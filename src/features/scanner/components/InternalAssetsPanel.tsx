import { CheckCircle2, HardDrive, Link2, Loader2, RefreshCw, ShieldAlert } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import type { DupInternalAssetGroup } from '@/entities/workspace';
import { commands } from '@/shared/api/tauri/bindings';
import { useSettings } from '@/entities/settings';
import { formatAppError } from '@/shared/lib/appError';
import { publishQueryScopes } from '@/shared/lib/queryRefresh';
import { formatBytes } from '@/shared/lib/utils/formatters';
import { toast } from '@/shared/ui/toast';
import { useHardlinkInternalAsset, useInternalAssetDuplicates } from '../hooks/useDedup';
import { filterInternalAssetGroups } from './optimize/optimizeModel';

interface InternalAssetsPanelProps {
  gameId: string;
}

export function InternalAssetsPanel({ gameId }: InternalAssetsPanelProps) {
  const { t } = useTranslation(['scanner']);
  const { settings } = useSettings();
  const safeModeActive = Boolean(settings?.safety?.runtime_safe_mode_by_game?.[gameId]);

  const {
    data: groups,
    isLoading,
    isFetching,
    error,
    refetch,
  } = useInternalAssetDuplicates(gameId, true);
  const hardlinkMutation = useHardlinkInternalAsset();
  const queryClient = useQueryClient();
  const [bulkPending, setBulkPending] = useState(false);
  const gameIdRef = useRef(gameId);
  useEffect(() => {
    gameIdRef.current = gameId;
  }, [gameId]);

  const allGroups = groups ?? [];
  const { visibleGroups, eligibleGroups, hiddenUnsafeCount, totalWastedBytes } =
    filterInternalAssetGroups(allGroups, safeModeActive);

  const handleHardlinkSingle = (group: DupInternalAssetGroup) => {
    hardlinkMutation.mutate({
      gameId,
      keeperPath: group.keeperPath,
      duplicatePaths: group.duplicatePaths,
      savedBytes: group.wastedBytes,
    });
  };

  const handleHardlinkAll = async () => {
    if (eligibleGroups.length === 0 || bulkPending) return;
    setBulkPending(true);
    let savedBytes = 0;
    let linkedGroups = 0;
    let failed = false;
    try {
      for (const group of eligibleGroups) {
        // Stop touching the previous game once the user switched away.
        if (gameIdRef.current !== gameId) break;
        await commands.dupHardlinkInternalAsset(gameId, group.keeperPath, group.duplicatePaths);
        savedBytes += group.wastedBytes;
        linkedGroups += 1;
      }
      toast.success(
        t('scanner:internal_assets.hardlink_all_success', {
          groups: linkedGroups,
          size: formatBytes(savedBytes),
        }),
      );
    } catch (err) {
      failed = true;
      toast.error(t('scanner:internal_assets.hardlink_failed', { error: formatAppError(err) }));
    } finally {
      // Earlier groups are already linked on disk even when a later one fails.
      if (linkedGroups > 0) {
        await publishQueryScopes(
          queryClient,
          ['dedupAll', 'folderStructure', 'dashboard'],
          'active',
        ).catch((error: unknown) => {
          toast.error(formatAppError(error));
        });
      }
      if (linkedGroups > 0 || failed) {
        await refetch().catch(() => undefined);
      }
      setBulkPending(false);
    }
  };

  return (
    <div className="space-y-4">
      <div className="card bg-base-100 border border-base-300 shadow-sm">
        <div className="card-body p-4 flex-row flex-wrap items-center justify-between gap-4">
          <div className="space-y-1">
            <h2 className="text-lg font-bold flex items-center gap-2">
              <HardDrive className="w-5 h-5 text-primary" />
              {t('scanner:internal_assets.title')}
            </h2>
            <p className="text-xs text-base-content/70 max-w-2xl">
              {t('scanner:internal_assets.description')}
            </p>
            {visibleGroups.length > 0 && (
              <div className="badge badge-sm badge-success badge-soft font-semibold mt-1">
                {t('scanner:internal_assets.reclaimable', {
                  size: formatBytes(totalWastedBytes),
                  count: visibleGroups.length,
                })}
              </div>
            )}
          </div>

          <div className="flex items-center gap-2">
            <button
              type="button"
              className="btn btn-sm btn-outline gap-2"
              disabled={isFetching || bulkPending}
              onClick={() => void refetch()}
            >
              <RefreshCw className={`w-4 h-4 ${isFetching ? 'animate-spin' : ''}`} />
              {t('scanner:internal_assets.scan_button')}
            </button>
            {eligibleGroups.length > 0 && (
              <button
                type="button"
                className="btn btn-sm btn-primary gap-2"
                disabled={bulkPending || hardlinkMutation.isPending}
                onClick={() => void handleHardlinkAll()}
              >
                {bulkPending ? (
                  <Loader2 className="w-4 h-4 animate-spin" />
                ) : (
                  <Link2 className="w-4 h-4" />
                )}
                {t('scanner:internal_assets.hardlink_all', { count: eligibleGroups.length })}
              </button>
            )}
          </div>
        </div>
      </div>

      {hiddenUnsafeCount > 0 && (
        <div className="alert alert-warning text-xs py-2">
          <ShieldAlert className="w-4 h-4 shrink-0" />
          <span>
            {t('scanner:internal_assets.safe_mode_blocked', { count: hiddenUnsafeCount })}
          </span>
        </div>
      )}

      {isLoading ? (
        <div className="flex flex-col items-center justify-center p-12 gap-3 bg-base-100 rounded-box border border-base-300">
          <span className="loading loading-spinner loading-md text-primary" />
          <p className="text-sm text-base-content/70">{t('scanner:internal_assets.scanning')}</p>
        </div>
      ) : error ? (
        <div className="alert alert-error text-sm">{formatAppError(error)}</div>
      ) : visibleGroups.length === 0 ? (
        <div className="card bg-base-100 border border-base-300 p-10 text-center items-center">
          <CheckCircle2 className="w-10 h-10 text-success mb-2" />
          <h3 className="text-base font-bold">{t('scanner:internal_assets.empty_title')}</h3>
          <p className="text-xs text-base-content/70 mt-1">
            {t('scanner:internal_assets.empty_desc')}
          </p>
        </div>
      ) : (
        <div className="grid grid-cols-1 gap-3">
          {visibleGroups.map((group) => {
            const busy = hardlinkMutation.isPending || bulkPending;
            return (
              <div
                key={group.groupId}
                className="card bg-base-100 border border-base-300 shadow-sm"
              >
                <div className="card-body p-4 gap-3">
                  <div className="flex flex-wrap items-start justify-between gap-3">
                    <div>
                      <div className="flex items-center gap-2 flex-wrap">
                        <span className="font-bold text-sm">{group.modDisplayName}</span>
                        <span className="badge badge-xs badge-ghost font-mono">
                          {t('scanner:internal_assets.each_size', {
                            size: formatBytes(group.fileSizeBytes),
                          })}
                        </span>
                        <span className="badge badge-xs badge-success badge-soft">
                          {t('scanner:internal_assets.save_badge', {
                            size: formatBytes(group.wastedBytes),
                          })}
                        </span>
                        {!group.isSafe && (
                          <span className="badge badge-xs badge-error badge-soft">
                            {t('scanner:table.unsafe')}
                          </span>
                        )}
                      </div>
                      <p className="text-xs text-base-content/60 font-mono truncate max-w-2xl mt-0.5">
                        {group.modFolderPath}
                      </p>
                    </div>

                    <button
                      type="button"
                      className="btn btn-xs btn-primary gap-1.5"
                      disabled={!group.canHardlink || busy}
                      title={group.hardlinkBlockReason ?? undefined}
                      onClick={() => handleHardlinkSingle(group)}
                    >
                      <Link2 className="w-3.5 h-3.5" />
                      {t('scanner:internal_assets.hardlink_group')}
                    </button>
                  </div>

                  {group.hardlinkBlockReason && (
                    <div className="text-xs text-warning">{group.hardlinkBlockReason}</div>
                  )}

                  <div className="bg-base-200/60 rounded-lg p-2.5 space-y-1.5 text-xs font-mono">
                    <div className="flex items-center gap-2 text-success font-semibold">
                      <span className="badge badge-xs badge-success">
                        {t('scanner:internal_assets.keeper_label')}
                      </span>
                      <span className="truncate" title={group.keeperPath}>
                        {group.keeperPath}
                      </span>
                    </div>
                    <div className="text-[11px] font-sans text-base-content/60 pt-1">
                      {t('scanner:internal_assets.copies_label', {
                        count: group.duplicatePaths.length,
                        modName: group.modDisplayName,
                      })}
                    </div>
                    {group.duplicatePaths.map((dupPath) => (
                      <div
                        key={dupPath}
                        className="truncate text-base-content/75 pl-2"
                        title={dupPath}
                      >
                        • {dupPath}
                      </div>
                    ))}
                  </div>
                </div>
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}
