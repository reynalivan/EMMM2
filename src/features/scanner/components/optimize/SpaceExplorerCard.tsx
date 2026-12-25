import { useQueryClient } from '@tanstack/react-query';
import { useEffect, useMemo, useRef, useState } from 'react';
import {
  Archive,
  FolderOpen,
  HardDriveDownload,
  HardDriveUpload,
  Loader2,
  Trash2,
} from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { commands } from '@/shared/api/tauri/bindings';
import type { ModSpaceEntryDto, SpaceExplorerReportDto } from '@/shared/api/tauri/bindings.gen';
import { formatAppError } from '@/shared/lib/appError';
import { publishQueryInvalidations, publishQueryScopes } from '@/shared/lib/queryRefresh';
import { formatBytes } from '@/shared/lib/utils/formatters';
import VirtualList from '@/shared/ui/components/ui/VirtualList';
import { toast } from '@/shared/ui/toast';
import { DiskTreeMap } from './DiskTreeMap';

type SpaceFilter = 'all' | 'disabled' | 'active' | 'large';
const LARGE_MOD_BYTES = 100 * 1024 * 1024;
const ROW_HEIGHT_PX = 58;

function subtractEntryFromReport(
  report: SpaceExplorerReportDto,
  entry: ModSpaceEntryDto,
): SpaceExplorerReportDto {
  const remainderBytes = Math.max(
    0,
    entry.totalBytes - entry.ddsBytes - entry.bufBytes - entry.junkBytes,
  );
  return {
    ...report,
    totalBytes: Math.max(0, report.totalBytes - entry.totalBytes),
    categories: {
      ...report.categories,
      ddsBytes: Math.max(0, report.categories.ddsBytes - entry.ddsBytes),
      bufBytes: Math.max(0, report.categories.bufBytes - entry.bufBytes),
      backupJunkBytes: Math.max(0, report.categories.backupJunkBytes - entry.junkBytes),
      otherBytes: Math.max(0, report.categories.otherBytes - remainderBytes),
    },
    mods: report.mods.filter((m) => m.folderPath !== entry.folderPath),
  };
}

interface SpaceExplorerCardProps {
  gameId: string;
  disabled: boolean;
  externalReport?: SpaceExplorerReportDto | null;
  alreadySavedBytes?: number;
  embedded?: boolean;
  onReportChange?: (report: SpaceExplorerReportDto) => void;
  onDeletedBytes?: (bytes: number) => void;
}

export function SpaceExplorerCard({
  gameId,
  disabled,
  externalReport,
  alreadySavedBytes = 0,
  embedded = false,
  onReportChange,
  onDeletedBytes,
}: SpaceExplorerCardProps) {
  const { t } = useTranslation(['scanner', 'common']);
  const queryClient = useQueryClient();
  const [internalReport, setInternalReport] = useState<SpaceExplorerReportDto | null>(null);
  const [filter, setFilter] = useState<SpaceFilter>('all');
  const [scanning, setScanning] = useState(false);
  const [compressingPath, setCompressingPath] = useState<string | null>(null);
  const [archivingPath, setArchivingPath] = useState<string | null>(null);
  const [pendingDelete, setPendingDelete] = useState<ModSpaceEntryDto | null>(null);
  const [deletingPath, setDeletingPath] = useState<string | null>(null);

  const report = externalReport !== undefined ? externalReport : internalReport;

  const gameIdRef = useRef(gameId);
  const scanReqIdRef = useRef(0);

  useEffect(() => {
    gameIdRef.current = gameId;
    scanReqIdRef.current += 1;
    setInternalReport(null);
    setFilter('all');
    setScanning(false);
    setCompressingPath(null);
    setArchivingPath(null);
    setPendingDelete(null);
    setDeletingPath(null);
  }, [gameId]);

  const handleAnalyze = async () => {
    const targetGameId = gameId;
    const reqId = ++scanReqIdRef.current;
    setScanning(true);
    try {
      const next = await commands.storageGetSpaceExplorer(targetGameId);
      if (gameIdRef.current !== targetGameId || scanReqIdRef.current !== reqId) return;
      setInternalReport(next);
      onReportChange?.(next);
    } catch (err) {
      if (gameIdRef.current === targetGameId && scanReqIdRef.current === reqId) {
        toast.error(formatAppError(err));
      }
    } finally {
      if (gameIdRef.current === targetGameId && scanReqIdRef.current === reqId) {
        setScanning(false);
      }
    }
  };

  const handleOpenFolder = async (folderPath: string) => {
    try {
      await commands.openInExplorer(gameId, folderPath);
    } catch (err) {
      toast.error(formatAppError(err));
    }
  };

  const publishSpaceChangeScopes = (targetGameId: string) => {
    void publishQueryInvalidations(queryClient, [['cold-storage', targetGameId]], 'active');
    void publishQueryScopes(
      queryClient,
      [
        'folderStructure',
        'workspaceViewModel',
        'objectRows',
        'objectCounts',
        'dashboard',
        'trash',
        'collectionRuntime',
        'dedupAll',
      ],
      'active',
    );
  };

  const handleNtfs = async (entry: ModSpaceEntryDto, compress: boolean) => {
    const targetGameId = gameId;
    setCompressingPath(entry.folderPath);
    try {
      await commands.storageSetNtfsCompression(
        targetGameId,
        entry.folderPath,
        compress,
        compress ? 'xpress_8k' : null,
      );
      if (gameIdRef.current !== targetGameId) return;
      toast.success(t('scanner:optimizer.optimize.space.ntfs_done', { name: entry.modName }));
    } catch (err) {
      if (gameIdRef.current === targetGameId) {
        toast.error(formatAppError(err));
      }
    } finally {
      if (gameIdRef.current === targetGameId) {
        setCompressingPath(null);
      }
    }
  };

  const handleArchiveMod = async (entry: ModSpaceEntryDto) => {
    if (entry.isEnabled || !entry.modId) return;
    const targetGameId = gameId;
    setArchivingPath(entry.folderPath);
    try {
      const res = await commands.coldStorageCompressMods(targetGameId, [entry.modId], 'zstd');
      if (gameIdRef.current !== targetGameId) return;
      if (res.processed > 0) {
        toast.success(`Archived "${entry.modName}" to Cold Storage`);
        if (res.reclaimedBytes > 0) {
          onDeletedBytes?.(res.reclaimedBytes);
        }
        publishSpaceChangeScopes(targetGameId);
        if (report) {
          const nextReport = subtractEntryFromReport(report, entry);
          setInternalReport(nextReport);
          onReportChange?.(nextReport);
        }
      } else {
        toast.error(res.errors[0] ?? `Could not archive "${entry.modName}"`);
      }
    } catch (err) {
      if (gameIdRef.current === targetGameId) {
        toast.error(formatAppError(err));
      }
    } finally {
      if (gameIdRef.current === targetGameId) {
        setArchivingPath(null);
      }
    }
  };

  const handleConfirmDelete = async () => {
    if (!pendingDelete) return;
    const target = pendingDelete;
    const targetGameId = gameId;
    setDeletingPath(target.folderPath);
    try {
      await commands.deleteMod(target.folderPath, targetGameId, null);
      if (gameIdRef.current !== targetGameId) return;
      setPendingDelete(null);
      onDeletedBytes?.(target.totalBytes);
      toast.success(`Moved "${target.modName}" to Recycle Bin (${formatBytes(target.totalBytes)})`);
      publishSpaceChangeScopes(targetGameId);
      if (report) {
        const nextReport = subtractEntryFromReport(report, target);
        setInternalReport(nextReport);
        onReportChange?.(nextReport);
      }
    } catch (err) {
      if (gameIdRef.current === targetGameId) {
        toast.error(formatAppError(err));
      }
    } finally {
      if (gameIdRef.current === targetGameId) {
        setDeletingPath(null);
      }
    }
  };

  const stats = useMemo(() => {
    const mods = report?.mods ?? [];
    let disabledCount = 0;
    let disabledBytes = 0;
    let activeCount = 0;
    let largeCount = 0;
    for (const m of mods) {
      if (!m.isEnabled) {
        disabledCount += 1;
        disabledBytes += m.totalBytes;
      } else {
        activeCount += 1;
      }
      if (m.totalBytes >= LARGE_MOD_BYTES) largeCount += 1;
    }
    return {
      allCount: mods.length,
      disabledCount,
      disabledBytes,
      activeCount,
      largeCount,
    };
  }, [report]);

  const filteredMods = useMemo(() => {
    const mods = report?.mods ?? [];
    const subset =
      filter === 'active'
        ? mods.filter((m) => m.isEnabled)
        : filter === 'disabled'
          ? mods.filter((m) => !m.isEnabled)
          : filter === 'large'
            ? mods.filter((m) => m.totalBytes >= LARGE_MOD_BYTES)
            : mods;
    return [...subset].sort((a, b) => b.totalBytes - a.totalBytes);
  }, [filter, report]);

  const categories = report
    ? [
        { key: 'cat_dds', bytes: report.categories.ddsBytes, cls: 'bg-primary' },
        { key: 'cat_buf', bytes: report.categories.bufBytes, cls: 'bg-secondary' },
        { key: 'cat_preview', bytes: report.categories.previewBytes, cls: 'bg-accent' },
        { key: 'cat_junk', bytes: report.categories.backupJunkBytes, cls: 'bg-warning' },
        { key: 'cat_archive', bytes: report.categories.archiveBytes, cls: 'bg-info' },
        { key: 'cat_other', bytes: report.categories.otherBytes, cls: 'bg-base-content/30' },
      ]
    : [];

  const body = (
    <div className="space-y-4 text-xs">
      {!embedded && (
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="space-y-0.5">
            <h3 className="text-sm font-semibold text-base-content">
              {t('scanner:optimizer.optimize.space.check_larger_title', 'Check Larger Mods')}
            </h3>
            <p className="text-xs text-base-content/65">
              {t(
                'scanner:optimizer.optimize.space.check_larger_desc',
                'See your biggest mods, compress folders, or move unused ones to Recycle Bin',
              )}
            </p>
          </div>
          <button
            type="button"
            className="btn btn-outline btn-xs gap-1.5"
            disabled={disabled || scanning}
            onClick={() => void handleAnalyze()}
          >
            {scanning && <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />}
            {t('scanner:optimizer.optimize.space.scan_short', 'Scan')}
          </button>
        </div>
      )}

      {report && (
        <>
          <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-3">
            <div className="rounded-xl border border-base-content/10 bg-base-200/35 px-3.5 py-2.5">
              <p className="text-[11px] font-medium text-base-content/60">
                {t('scanner:optimizer.optimize.space.stat_current', 'Current storage')}
              </p>
              <p className="mt-0.5 text-lg font-semibold tabular-nums text-base-content">
                {formatBytes(report.totalBytes)}
              </p>
            </div>
            <div className="rounded-xl border border-base-content/10 bg-base-200/35 px-3.5 py-2.5">
              <p className="text-[11px] font-medium text-base-content/60">
                {t('scanner:optimizer.optimize.space.stat_saved', 'Already saved')}
              </p>
              <p className="mt-0.5 text-lg font-semibold tabular-nums text-success">
                {formatBytes(alreadySavedBytes)}
              </p>
            </div>
            <div className="rounded-xl border border-base-content/10 bg-base-200/35 px-3.5 py-2.5">
              <p className="text-[11px] font-medium text-base-content/60">
                {t('scanner:optimizer.optimize.space.stat_disabled', 'Disabled mods')}
              </p>
              <p className="mt-0.5 text-lg font-semibold tabular-nums text-warning">
                {formatBytes(stats.disabledBytes)}{' '}
                <span className="text-xs font-normal text-base-content/60">
                  ({stats.disabledCount})
                </span>
              </p>
            </div>
          </div>

          <div className="space-y-1.5">
            <div className="flex h-2 w-full overflow-hidden rounded-full bg-base-content/10">
              {categories.map((cat) => {
                const pct = report.totalBytes > 0 ? (cat.bytes / report.totalBytes) * 100 : 0;
                if (pct < 0.5) return null;
                return (
                  <div
                    key={cat.key}
                    className={cat.cls}
                    style={{ width: `${pct}%` }}
                    title={`${t(`scanner:optimizer.optimize.space.${cat.key}`)}: ${formatBytes(cat.bytes)}`}
                  />
                );
              })}
            </div>
            <div className="flex flex-wrap gap-x-3 gap-y-1 text-[11px]">
              {categories.map((cat) => (
                <span
                  key={cat.key}
                  className="inline-flex items-center gap-1.5 text-base-content/70"
                >
                  <span className={`h-2 w-2 rounded-full ${cat.cls}`} aria-hidden="true" />
                  {t(`scanner:optimizer.optimize.space.${cat.key}`)}{' '}
                  <strong className="font-mono font-medium tabular-nums text-base-content/85">
                    {formatBytes(cat.bytes)}
                  </strong>
                </span>
              ))}
            </div>
          </div>

          <div className="flex flex-wrap gap-1">
            {(
              [
                ['all', `All ${stats.allCount}`],
                ['disabled', `Disabled ${stats.disabledCount}`],
                ['active', `Active ${stats.activeCount}`],
                ['large', `Over 100 MB ${stats.largeCount}`],
              ] as const
            ).map(([key, label]) => (
              <button
                key={key}
                type="button"
                onClick={() => setFilter(key)}
                className={`rounded-md px-2.5 py-1 text-[11px] font-medium tabular-nums transition-[transform,background-color,color] duration-150 ease-out active:scale-[0.97] motion-reduce:transform-none ${
                  filter === key
                    ? 'bg-base-content/12 text-base-content'
                    : 'text-base-content/60 hover:bg-base-content/6 hover:text-base-content'
                }`}
              >
                {label}
              </button>
            ))}
          </div>

          {pendingDelete && (
            <div
              role="alert"
              className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-error/30 bg-error/[0.06] px-3 py-2.5"
            >
              <p className="text-xs text-base-content">
                {t('scanner:optimizer.optimize.space.delete_prefix', 'Move')}{' '}
                <strong className="font-semibold">{pendingDelete.modName}</strong>{' '}
                {`(${formatBytes(pendingDelete.totalBytes)})`}{' '}
                {t('scanner:optimizer.optimize.space.delete_suffix', 'to Recycle Bin?')}
              </p>
              <div className="flex shrink-0 items-center gap-1.5">
                <button
                  type="button"
                  className="btn btn-ghost btn-xs"
                  disabled={deletingPath !== null}
                  onClick={() => setPendingDelete(null)}
                >
                  {t('common:actions.cancel', 'Cancel')}
                </button>
                <button
                  type="button"
                  className="btn btn-error btn-xs gap-1"
                  disabled={deletingPath !== null}
                  onClick={() => void handleConfirmDelete()}
                >
                  {deletingPath && <Loader2 className="h-3 w-3 animate-spin" aria-hidden="true" />}
                  {t('scanner:optimizer.optimize.space.move_to_recycle_bin', 'Move to Recycle Bin')}
                </button>
              </div>
            </div>
          )}

          {filteredMods.length === 0 ? (
            <p className="py-6 text-center text-xs text-base-content/60">
              {t('scanner:optimizer.optimize.space.empty')}
            </p>
          ) : (
            <div className="space-y-4">
              <DiskTreeMap
                mods={filteredMods}
                busyPath={deletingPath}
                onOpenFolder={(path) => void handleOpenFolder(path)}
                onRequestDelete={setPendingDelete}
              />
              <div className="space-y-1.5">
                <div className="flex items-center justify-between px-1 text-[11px] font-medium text-base-content/60">
                  <span>
                    {t(
                      'scanner:optimizer.optimize.space.largest_title',
                      'Largest mods (sorted by size)',
                    )}
                  </span>
                  <span className="tabular-nums">
                    {t('scanner:optimizer.optimize.space.mod_count', {
                      count: filteredMods.length,
                      defaultValue: '{{count}} mod(s)',
                    })}
                  </span>
                </div>
                <div className="overflow-hidden rounded-lg border border-base-content/10 bg-base-200/20">
                  <VirtualList
                    items={filteredMods}
                    getItemKey={(item) => item.folderPath}
                    estimateSize={() => ROW_HEIGHT_PX}
                    overscan={8}
                    ariaLabel="Check Larger Mods"
                    className="max-h-80"
                    contentClassName="divide-y divide-base-content/10"
                    renderItem={(item) => {
                      const busyRow =
                        compressingPath === item.folderPath ||
                        archivingPath === item.folderPath ||
                        deletingPath === item.folderPath;
                      return (
                        <div className="flex h-[58px] items-center justify-between gap-2 px-3 py-1.5">
                          <div className="min-w-0">
                            <div className="flex items-center gap-1.5">
                              <span className="truncate font-medium text-base-content">
                                {item.modName}
                              </span>
                              <span
                                className={`badge badge-xs ${
                                  item.isEnabled ? 'badge-ghost' : 'badge-warning badge-soft'
                                }`}
                              >
                                {item.isEnabled ? 'Active' : 'Disabled'}
                              </span>
                            </div>
                            <div className="truncate font-mono text-[11px] tabular-nums text-base-content/60">
                              {t('scanner:optimizer.optimize.space.row_meta', {
                                total: formatBytes(item.totalBytes),
                                dds: formatBytes(item.ddsBytes),
                                buf: formatBytes(item.bufBytes),
                              })}
                            </div>
                          </div>
                          <div className="flex shrink-0 items-center gap-1">
                            <button
                              type="button"
                              className="btn btn-ghost btn-xs btn-square"
                              title={t('scanner:optimizer.optimize.space.open_folder')}
                              aria-label={t('scanner:optimizer.optimize.space.open_folder')}
                              onClick={() => void handleOpenFolder(item.folderPath)}
                            >
                              <FolderOpen className="h-3.5 w-3.5" aria-hidden="true" />
                            </button>
                            <button
                              type="button"
                              className="btn btn-ghost btn-xs btn-square"
                              disabled={busyRow}
                              title={t('scanner:optimizer.optimize.space.ntfs_compress')}
                              aria-label={t('scanner:optimizer.optimize.space.ntfs_compress')}
                              onClick={() => void handleNtfs(item, true)}
                            >
                              {compressingPath === item.folderPath ? (
                                <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
                              ) : (
                                <HardDriveDownload className="h-3.5 w-3.5" aria-hidden="true" />
                              )}
                            </button>
                            <button
                              type="button"
                              className="btn btn-ghost btn-xs btn-square"
                              disabled={busyRow}
                              title={t('scanner:optimizer.optimize.space.ntfs_decompress')}
                              aria-label={t('scanner:optimizer.optimize.space.ntfs_decompress')}
                              onClick={() => void handleNtfs(item, false)}
                            >
                              <HardDriveUpload className="h-3.5 w-3.5" aria-hidden="true" />
                            </button>
                            {!item.isEnabled && item.modId && (
                              <button
                                type="button"
                                className="btn btn-outline btn-xs gap-1"
                                disabled={busyRow}
                                title={t(
                                  'scanner:optimizer.optimize.space.archive_title',
                                  'Archive to Cold Storage',
                                )}
                                onClick={() => void handleArchiveMod(item)}
                              >
                                {archivingPath === item.folderPath ? (
                                  <Loader2 className="h-3 w-3 animate-spin" aria-hidden="true" />
                                ) : (
                                  <Archive className="h-3 w-3" aria-hidden="true" />
                                )}
                                <span className="hidden sm:inline">
                                  {t('scanner:optimizer.view_archive', 'Archive')}
                                </span>
                              </button>
                            )}
                            <button
                              type="button"
                              className="btn btn-outline btn-error btn-xs gap-1"
                              disabled={busyRow}
                              onClick={() => setPendingDelete(item)}
                            >
                              <Trash2 className="h-3 w-3" aria-hidden="true" />
                              <span className="hidden sm:inline">
                                {t('common:actions.delete', 'Delete')}
                              </span>
                            </button>
                          </div>
                        </div>
                      );
                    }}
                  />
                </div>
              </div>
            </div>
          )}
        </>
      )}
    </div>
  );

  if (embedded) {
    return body;
  }

  return (
    <section className="rounded-xl border border-base-content/10 bg-base-200/30 p-4">
      {body}
    </section>
  );
}
