'use no memo';

import { useQuery, useQueryClient } from '@tanstack/react-query';
import { useVirtualizer } from '@tanstack/react-virtual';
import { RefreshCw, Trash2 } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useSettings } from '@/entities/settings';
import { commands } from '@/shared/api/tauri/bindings';
import type {
  JunkOrphanReportDto,
  SpaceExplorerReportDto,
  TextureBackupSummary,
} from '@/shared/api/tauri/bindings.gen';
import { formatAppError } from '@/shared/lib/appError';
import { publishQueryScopes } from '@/shared/lib/queryRefresh';
import { formatBytes } from '@/shared/lib/utils/formatters';
import {
  StatusChecklistRow as CleanupRow,
  type ChecklistRowStatus as RowStatus,
} from '@/shared/ui/components/ui/StatusChecklistRow';
import { useToastStore } from '@/shared/ui/toast';
import { OptimizerToolModal } from './optimize/OptimizerToolModal';
import { SpaceExplorerCard } from './optimize/SpaceExplorerCard';

type CleanupModalId = 'junk' | 'backups' | 'empty' | 'dumps' | 'large_mods' | null;

interface CleanupPanelProps {
  gameId: string;
  modPath?: string;
}

export function CleanupPanel({ gameId, modPath = '' }: CleanupPanelProps) {
  const { t } = useTranslation(['settings', 'scanner', 'common']);
  const queryClient = useQueryClient();
  const { settings } = useSettings();
  const safeModeActive = Boolean(settings?.safety?.runtime_safe_mode_by_game?.[gameId]);
  const addToast = useToastStore((state) => state.addToast);

  const [activeModal, setActiveModal] = useState<CleanupModalId>(null);
  const [busyKeys, setBusyKeys] = useState<Set<string>>(() => new Set());
  const [scanningAll, setScanningAll] = useState(false);
  const [checksDone, setChecksDone] = useState(0);
  const [totalChecks, setTotalChecks] = useState(5);
  const [hasScanned, setHasScanned] = useState(false);
  const contextGenerationRef = useRef(0);

  const beginBusy = (key: string) => {
    setBusyKeys((prev) => {
      const next = new Set(prev);
      next.add(key);
      return next;
    });
  };
  const endBusy = (key: string, generation: number) => {
    if (contextGenerationRef.current !== generation) return;
    setBusyKeys((prev) => {
      if (!prev.has(key)) return prev;
      const next = new Set(prev);
      next.delete(key);
      return next;
    });
  };
  const isBusy = (key: string) => busyKeys.has(key);
  const anyBusy = busyKeys.size > 0;

  const [junkReport, setJunkReport] = useState<JunkOrphanReportDto | null>(null);
  const [selectedJunk, setSelectedJunk] = useState<Set<string>>(new Set());

  const [backupSummary, setBackupSummary] = useState<TextureBackupSummary | null>(null);

  const [emptyScanned, setEmptyScanned] = useState(false);
  const [emptyFolders, setEmptyFolders] = useState<
    Array<{ path: string; relative_path: string; sidecar_files: string[] }>
  >([]);
  const [selectedEmpty, setSelectedEmpty] = useState<Set<string>>(() => new Set());
  const junkScrollRef = useRef<HTMLDivElement>(null);

  const [spaceReport, setSpaceReport] = useState<SpaceExplorerReportDto | null>(null);
  const [spaceError, setSpaceError] = useState<string | null>(null);
  const [sessionSavedBytes, setSessionSavedBytes] = useState(0);

  const dumpsQuery = useQuery({
    queryKey: ['frameDumps', gameId],
    queryFn: () => commands.listFrameDumps(gameId),
    enabled: false,
    staleTime: 15_000,
  });

  const publishCleanupScopes = () => {
    void publishQueryScopes(
      queryClient,
      [
        'folderStructure',
        'workspaceViewModel',
        'objectRows',
        'objectCounts',
        'dashboard',
        'dedupAll',
      ],
      'active',
    );
  };

  const coldOverviewQuery = useQuery({
    queryKey: ['cold-storage', gameId, 'reclaimed'],
    queryFn: () => commands.coldStorageGetOverview(gameId, 30),
    enabled: Boolean(gameId),
    staleTime: 30_000,
  });

  useEffect(() => {
    contextGenerationRef.current += 1;
    setActiveModal(null);
    setBusyKeys(new Set());
    setScanningAll(false);
    setChecksDone(0);
    setTotalChecks(5);
    setHasScanned(false);
    setJunkReport(null);
    setSelectedJunk(new Set());
    setBackupSummary(null);
    setEmptyScanned(false);
    setEmptyFolders([]);
    setSelectedEmpty(new Set());
    setSpaceReport(null);
    setSpaceError(null);
    setSessionSavedBytes(0);
  }, [gameId, modPath]);

  const alreadySavedBytes = (coldOverviewQuery.data?.totalReclaimedBytes ?? 0) + sessionSavedBytes;

  const handleScanJunk = async () => {
    const generation = contextGenerationRef.current;
    beginBusy('scan-junk');
    try {
      const next = await commands.storageScanJunkOrphans(gameId);
      if (contextGenerationRef.current !== generation) return;
      setJunkReport(next);
      setSelectedJunk(new Set(next.items.filter((i) => i.kind === 'junk').map((i) => i.path)));
    } catch (error) {
      if (contextGenerationRef.current !== generation) return;
      addToast('error', formatAppError(error));
    } finally {
      endBusy('scan-junk', generation);
    }
  };

  const handleTrashJunk = async () => {
    if (selectedJunk.size === 0) return;
    const generation = contextGenerationRef.current;
    beginBusy('trash-junk');
    try {
      const res = await commands.storageTrashJunkOrphans(gameId, Array.from(selectedJunk));
      if (contextGenerationRef.current !== generation) return;
      addToast(
        'success',
        `Moved ${res.trashedCount} file(s) to Recycle Bin (${formatBytes(res.freedBytes)})`,
      );
      publishCleanupScopes();
      setActiveModal(null);
      await handleScanJunk();
    } catch (error) {
      if (contextGenerationRef.current !== generation) return;
      addToast('error', formatAppError(error));
    } finally {
      endBusy('trash-junk', generation);
    }
  };

  const handleScanBackups = async () => {
    if (!modPath || safeModeActive) return;
    const generation = contextGenerationRef.current;
    beginBusy('scan-backups');
    try {
      const next = await commands.textureToolsInspectBackups(gameId, modPath);
      if (contextGenerationRef.current !== generation) return;
      setBackupSummary(next);
    } catch (error) {
      if (contextGenerationRef.current !== generation) return;
      addToast('error', formatAppError(error));
    } finally {
      endBusy('scan-backups', generation);
    }
  };

  const handleDeleteBackups = async () => {
    if (!modPath || safeModeActive) return;
    const generation = contextGenerationRef.current;
    beginBusy('delete-backups');
    try {
      const deleted = await commands.textureToolsDeleteBackups(gameId, modPath);
      if (contextGenerationRef.current !== generation) return;
      setBackupSummary({ file_count: 0, total_bytes: 0 });
      setActiveModal(null);
      addToast(
        'success',
        `Removed ${deleted.file_count} backup file(s) (${formatBytes(deleted.total_bytes)})`,
      );
      publishCleanupScopes();
    } catch (error) {
      if (contextGenerationRef.current !== generation) return;
      addToast('error', formatAppError(error));
    } finally {
      endBusy('delete-backups', generation);
    }
  };

  const junkItems = junkReport?.items ?? [];
  // TanStack Virtual exposes imperative methods that React Compiler cannot safely memoize.
  // eslint-disable-next-line react-hooks/incompatible-library
  const junkVirtualizer = useVirtualizer({
    count: junkItems.length,
    getScrollElement: () => junkScrollRef.current,
    estimateSize: () => 52,
    overscan: 10,
  });

  const handleScanEmpty = async () => {
    const generation = contextGenerationRef.current;
    beginBusy('scan-empty');
    try {
      const results = await commands.scanEmptyModFolders(gameId);
      if (contextGenerationRef.current !== generation) return;
      setEmptyFolders(results);
      setSelectedEmpty(new Set(results.map((item) => item.path)));
      setEmptyScanned(true);
    } catch (error) {
      if (contextGenerationRef.current !== generation) return;
      addToast('error', formatAppError(error));
    } finally {
      endBusy('scan-empty', generation);
    }
  };

  const handleCleanEmpty = async () => {
    if (selectedEmpty.size === 0) return;
    const generation = contextGenerationRef.current;
    beginBusy('clean-empty');
    try {
      const res = await commands.cleanEmptyModFolders(gameId, Array.from(selectedEmpty));
      if (contextGenerationRef.current !== generation) return;
      addToast(
        'success',
        t('settings:diagnostics.dialogs.empty_cleaned', { count: res.deleted_paths.length }),
      );
      const deletedSet = new Set(res.deleted_paths);
      setEmptyFolders((prev) => prev.filter((item) => !deletedSet.has(item.path)));
      setSelectedEmpty(new Set());
      setActiveModal(null);
      publishCleanupScopes();
    } catch (error) {
      if (contextGenerationRef.current !== generation) return;
      addToast('error', formatAppError(error));
    } finally {
      endBusy('clean-empty', generation);
    }
  };

  const handleDeleteDump = async (name: string) => {
    const generation = contextGenerationRef.current;
    const key = `dump:${name}`;
    beginBusy(key);
    try {
      const res = await commands.deleteFrameDumps(gameId, [name], false);
      if (contextGenerationRef.current !== generation) return;
      addToast(
        'success',
        t('settings:maintenance.frame_dumps.deleted', {
          count: res.deleted_names.length,
          size: formatBytes(res.reclaimed_bytes),
        }),
      );
      publishCleanupScopes();
      await dumpsQuery.refetch();
    } catch (error) {
      if (contextGenerationRef.current !== generation) return;
      addToast('error', formatAppError(error));
    } finally {
      endBusy(key, generation);
    }
  };

  const handlePurgeSavedStates = async () => {
    if (!gameId) return;
    const generation = contextGenerationRef.current;
    beginBusy('purge-saved-states');
    try {
      const removed = await commands.purgeOrphanedUserIniVarsCmd(gameId);
      if (contextGenerationRef.current !== generation) return;
      addToast(
        'success',
        t('settings:maintenance.mod_diagnostics.clean_saved_states_done', { count: removed }),
      );
      publishCleanupScopes();
    } catch (error) {
      if (contextGenerationRef.current !== generation) return;
      addToast('error', formatAppError(error));
    } finally {
      endBusy('purge-saved-states', generation);
    }
  };

  const handleScanSpace = async () => {
    const generation = contextGenerationRef.current;
    beginBusy('scan-large-mods');
    setSpaceError(null);
    try {
      const next = await commands.storageGetSpaceExplorer(gameId);
      if (contextGenerationRef.current !== generation) return;
      setSpaceReport(next);
    } catch (error) {
      if (contextGenerationRef.current !== generation) return;
      const msg = formatAppError(error);
      setSpaceError(msg);
      addToast('error', msg);
    } finally {
      endBusy('scan-large-mods', generation);
    }
  };

  const handleScanAll = async () => {
    const generation = contextGenerationRef.current;
    const track = (task: Promise<unknown>) =>
      task.finally(() => {
        if (contextGenerationRef.current === generation) {
          setChecksDone((count) => count + 1);
        }
      });
    const tasks: Promise<unknown>[] = [
      track(handleScanJunk()),
      track(handleScanEmpty()),
      track(dumpsQuery.refetch()),
      track(handleScanSpace()),
    ];
    if (modPath && !safeModeActive) {
      tasks.push(track(handleScanBackups()));
    }
    setTotalChecks(tasks.length);
    setScanningAll(true);
    setHasScanned(true);
    setChecksDone(0);
    try {
      await Promise.allSettled(tasks);
    } finally {
      if (contextGenerationRef.current === generation) {
        setScanningAll(false);
      }
    }
  };

  const dumps = dumpsQuery.data ?? [];
  const spaceDisabledStats = spaceReport
    ? spaceReport.mods.reduce(
        (acc, mod) => {
          if (!mod.isEnabled) {
            acc.count += 1;
            acc.bytes += mod.totalBytes;
          }
          return acc;
        },
        { count: 0, bytes: 0 },
      )
    : null;
  const junkStatus: RowStatus = junkReport ? (junkReport.items.length > 0 ? 'warn' : 'ok') : 'idle';
  const backupStatus: RowStatus = backupSummary
    ? backupSummary.file_count > 0
      ? 'warn'
      : 'ok'
    : 'idle';
  const emptyStatus: RowStatus = emptyScanned ? (emptyFolders.length > 0 ? 'warn' : 'ok') : 'idle';
  const dumpsStatus: RowStatus = dumpsQuery.isFetched ? (dumps.length > 0 ? 'warn' : 'ok') : 'idle';
  const spaceStatus: RowStatus = spaceError
    ? 'error'
    : spaceReport
      ? (spaceDisabledStats?.count ?? 0) > 0
        ? 'warn'
        : 'ok'
      : 'idle';

  const junkTotalBytes = junkReport
    ? junkReport.items.reduce((sum, item) => sum + item.sizeBytes, 0)
    : 0;
  const dumpsTotalBytes = dumps.reduce((sum, item) => sum + item.size_bytes, 0);
  const totalPotentialBytes = junkTotalBytes + (backupSummary?.total_bytes ?? 0) + dumpsTotalBytes;
  const totalItemsFound =
    (junkReport?.items.length ?? 0) +
    (backupSummary?.file_count ?? 0) +
    emptyFolders.length +
    dumps.length;
  const needReviewCount = [junkStatus, backupStatus, emptyStatus, dumpsStatus, spaceStatus].filter(
    (status) => status === 'warn',
  ).length;
  const scanPercent = totalChecks > 0 ? Math.round((checksDone / totalChecks) * 100) : 0;
  const showResults =
    hasScanned ||
    Boolean(junkReport) ||
    Boolean(backupSummary) ||
    emptyScanned ||
    dumpsQuery.isFetched ||
    Boolean(spaceReport);

  return (
    <div className="space-y-4">
      <header className="flex flex-wrap items-start justify-between gap-3">
        <div className="space-y-1">
          <h1 className="text-base font-semibold text-base-content">
            {t('scanner:optimizer.view_cleanup', 'Cleanup')}
          </h1>
          <p className="text-xs text-base-content/65">
            {t(
              'scanner:cleanup.panel_desc',
              'Find leftover, backup, and temporary files. Everything goes to Recycle Bin',
            )}
          </p>
          {scanningAll && (
            <div className="flex max-w-xs items-center gap-2 pt-1">
              <div
                role="progressbar"
                aria-valuenow={scanPercent}
                aria-valuemin={0}
                aria-valuemax={100}
                className="h-1.5 flex-1 overflow-hidden rounded-full bg-base-content/10"
              >
                <div
                  className="h-full rounded-full bg-primary transition-[width] duration-300 ease-out"
                  style={{ width: `${Math.max(checksDone > 0 ? scanPercent : 10, 0)}%` }}
                />
              </div>
              <span className="min-w-8 text-right text-[11px] font-medium tabular-nums text-base-content/70">
                {scanPercent}%
              </span>
            </div>
          )}
        </div>
        <button
          type="button"
          className={`btn btn-sm gap-1.5 whitespace-nowrap ${
            showResults ? 'btn-outline' : 'btn-primary'
          }`}
          disabled={scanningAll || anyBusy || dumpsQuery.isFetching}
          onClick={() => void handleScanAll()}
        >
          <RefreshCw
            size={14}
            className={scanningAll ? 'animate-spin' : undefined}
            aria-hidden="true"
          />
          {scanningAll ? 'Scanning...' : showResults ? 'Rescan' : 'Start Scan'}
        </button>
      </header>

      {showResults && (
        <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-3">
          <div className="rounded-xl border border-base-content/10 bg-base-200/35 px-4 py-3">
            <p className="text-[11px] font-medium text-base-content/60">
              {t('scanner:optimizer.checklist.need_review', 'Need Review')}
            </p>
            <p
              className={`mt-0.5 text-2xl font-semibold tabular-nums ${
                needReviewCount > 0 ? 'text-warning' : 'text-success'
              }`}
            >
              {needReviewCount}
            </p>
          </div>
          <div className="rounded-xl border border-base-content/10 bg-base-200/35 px-4 py-3">
            <p className="text-[11px] font-medium text-base-content/60">
              {t('scanner:optimizer.checklist.potential_savings', 'Potential Savings')}
            </p>
            <p className="mt-0.5 text-2xl font-semibold tabular-nums text-base-content">
              {formatBytes(totalPotentialBytes)}
            </p>
          </div>
          <div className="rounded-xl border border-base-content/10 bg-base-200/35 px-4 py-3">
            <p className="text-[11px] font-medium text-base-content/60">
              {t('scanner:cleanup.items_found', 'Items Found')}
            </p>
            <p className="mt-0.5 text-2xl font-semibold tabular-nums text-base-content">
              {totalItemsFound.toLocaleString()}
            </p>
          </div>
        </div>
      )}

      <div className="divide-y divide-base-content/10 overflow-hidden rounded-xl border border-base-content/10 bg-base-200/30">
        <CleanupRow
          status={junkStatus}
          loading={isBusy('scan-junk')}
          title="Junk & Orphan Files"
          detail={
            junkStatus === 'ok'
              ? 'No junk or orphan files found'
              : 'Leftover .bak, .tmp, .zip files and unused source files'
          }
          badge={
            junkStatus === 'warn' && junkReport
              ? `${junkReport.items.length} files · ${formatBytes(junkTotalBytes)}`
              : undefined
          }
          actionLabel={junkStatus === 'warn' ? 'Review' : 'Scan'}
          onAction={() => {
            if (junkStatus === 'warn') setActiveModal('junk');
            else void handleScanJunk();
          }}
          onRowClick={junkReport ? () => setActiveModal('junk') : undefined}
        />

        <CleanupRow
          status={backupStatus}
          loading={isBusy('scan-backups')}
          title="Old Texture Backups"
          detail={
            safeModeActive
              ? 'Disabled while Safe Mode is active'
              : backupStatus === 'ok'
                ? 'No old texture backups found'
                : 'Backup files kept after previous texture resizes'
          }
          badge={
            backupStatus === 'warn' && backupSummary
              ? `${backupSummary.file_count} files · ${formatBytes(backupSummary.total_bytes)}`
              : undefined
          }
          actionLabel={backupStatus === 'warn' ? 'Review' : 'Scan'}
          onAction={() => {
            if (backupStatus === 'warn') setActiveModal('backups');
            else void handleScanBackups();
          }}
          onRowClick={backupSummary ? () => setActiveModal('backups') : undefined}
        />

        <CleanupRow
          status={emptyStatus}
          loading={isBusy('scan-empty')}
          title={t('settings:maintenance.clean_empty_title')}
          detail={
            emptyStatus === 'ok'
              ? t('settings:maintenance.clean_empty_none')
              : t('settings:maintenance.clean_empty_desc')
          }
          badge={emptyStatus === 'warn' ? `${emptyFolders.length} folders` : undefined}
          actionLabel={emptyStatus === 'warn' ? 'Review' : 'Scan'}
          onAction={() => {
            if (emptyStatus === 'warn') setActiveModal('empty');
            else void handleScanEmpty();
          }}
          onRowClick={emptyScanned ? () => setActiveModal('empty') : undefined}
        />

        <CleanupRow
          status={dumpsStatus}
          loading={dumpsQuery.isFetching}
          title={t('settings:maintenance.frame_dumps.title')}
          detail={
            dumpsStatus === 'ok'
              ? t('settings:maintenance.frame_dumps.empty')
              : t('settings:maintenance.frame_dumps.desc')
          }
          badge={
            dumpsStatus === 'warn'
              ? `${dumps.length} dumps · ${formatBytes(dumpsTotalBytes)}`
              : undefined
          }
          actionLabel={dumpsStatus === 'warn' ? 'Review' : 'Scan'}
          onAction={() => {
            if (dumpsStatus === 'warn') setActiveModal('dumps');
            else void dumpsQuery.refetch();
          }}
          onRowClick={dumpsQuery.isFetched ? () => setActiveModal('dumps') : undefined}
        />

        <CleanupRow
          status="idle"
          loading={isBusy('purge-saved-states')}
          title="Saved state for deleted mods"
          detail="Remove leftover saved variable entries for uninstalled mods"
          actionLabel={t('settings:diagnostics.actions.clean')}
          actionDisabled={!gameId || isBusy('purge-saved-states')}
          onAction={() => void handlePurgeSavedStates()}
        />
      </div>

      <section className="space-y-2">
        <h2 className="px-1 text-xs font-medium text-base-content/65">
          {t('scanner:cleanup.storage_breakdown', 'Storage breakdown')}
        </h2>
        <div className="divide-y divide-base-content/10 overflow-hidden rounded-xl border border-base-content/10 bg-base-200/30">
          <CleanupRow
            status={spaceStatus}
            loading={isBusy('scan-large-mods')}
            title="Check Larger Mods"
            detail={
              spaceStatus === 'error'
                ? (spaceError ?? 'Scan failed')
                : spaceReport
                  ? `${formatBytes(spaceReport.totalBytes)} used · ${formatBytes(alreadySavedBytes)} already saved`
                  : 'Disk tree preview of your biggest mods — compress folders or move unused ones to Recycle Bin'
            }
            badge={
              spaceDisabledStats && spaceDisabledStats.count > 0
                ? `${formatBytes(spaceDisabledStats.bytes)} disabled`
                : undefined
            }
            actionLabel={spaceReport ? 'Review' : 'Scan'}
            onAction={() => {
              if (spaceReport) setActiveModal('large_mods');
              else void handleScanSpace();
            }}
            onRowClick={spaceReport ? () => setActiveModal('large_mods') : undefined}
          />
        </div>
      </section>

      {/* Junk & Orphans Modal */}
      <OptimizerToolModal
        open={activeModal === 'junk'}
        title="Junk & Orphan Files"
        description="Junk files are checked by default. Orphan source files stay unchecked for safety"
        size="wide"
        headerAction={
          <button
            type="button"
            className="btn btn-outline btn-xs gap-1.5"
            disabled={isBusy('scan-junk')}
            onClick={() => void handleScanJunk()}
          >
            <RefreshCw
              size={13}
              className={isBusy('scan-junk') ? 'animate-spin' : undefined}
              aria-hidden="true"
            />
            {t('settings:diagnostics.actions.rescan', 'Rescan')}
          </button>
        }
        footer={
          <>
            <span className="text-[11px] text-base-content/60">
              {t('scanner:cleanup.recycle_bin_note', 'Sent safely to Recycle Bin')}
            </span>
            <div className="flex items-center gap-2">
              <button
                type="button"
                className="btn btn-ghost btn-sm"
                onClick={() => setActiveModal(null)}
              >
                {t('common:actions.close', 'Close')}
              </button>
              <button
                type="button"
                className="btn btn-primary btn-sm gap-1.5"
                disabled={selectedJunk.size === 0 || isBusy('trash-junk')}
                onClick={() => void handleTrashJunk()}
              >
                <Trash2 size={14} aria-hidden="true" />
                {t('scanner:cleanup.move_to_recycle_bin', {
                  count: selectedJunk.size,
                  defaultValue: 'Move {{count}} to Recycle Bin',
                })}
              </button>
            </div>
          </>
        }
        onClose={() => setActiveModal(null)}
      >
        {junkItems.length === 0 ? (
          <p className="py-6 text-center text-xs text-base-content/60">
            {t('scanner:cleanup.junk_empty', 'No junk or orphan files found')}
          </p>
        ) : (
          <div
            ref={junkScrollRef}
            className="max-h-96 overflow-y-auto rounded-lg border border-base-content/10 bg-base-200/20 text-xs"
          >
            <ul
              className="relative w-full"
              style={{ height: `${junkVirtualizer.getTotalSize()}px` }}
            >
              {junkVirtualizer.getVirtualItems().map((virtualRow) => {
                const item = junkItems[virtualRow.index];
                if (!item) return null;
                const checked = selectedJunk.has(item.path);
                return (
                  <li
                    key={item.path}
                    data-index={virtualRow.index}
                    ref={junkVirtualizer.measureElement}
                    className="absolute left-0 top-0 w-full border-b border-base-content/10 px-3 py-2 last:border-b-0"
                    style={{ transform: `translateY(${virtualRow.start}px)` }}
                  >
                    <label className="flex cursor-pointer items-center justify-between gap-2">
                      <span className="flex min-w-0 items-center gap-2.5">
                        <input
                          type="checkbox"
                          className="checkbox checkbox-xs checkbox-primary"
                          checked={checked}
                          onChange={() =>
                            setSelectedJunk((prev) => {
                              const next = new Set(prev);
                              if (next.has(item.path)) next.delete(item.path);
                              else next.add(item.path);
                              return next;
                            })
                          }
                        />
                        <span className="min-w-0">
                          <span className="block break-all font-mono text-[11px] text-base-content/85">
                            {item.relPath}
                          </span>
                          <span className="text-[11px] text-base-content/55">
                            {item.kind === 'junk' ? 'Junk' : 'Orphan source'}
                          </span>
                        </span>
                      </span>
                      <span className="shrink-0 font-mono text-[11px] tabular-nums text-base-content/70">
                        {formatBytes(item.sizeBytes)}
                      </span>
                    </label>
                  </li>
                );
              })}
            </ul>
          </div>
        )}
      </OptimizerToolModal>

      {/* Old Texture Backups Modal */}
      <OptimizerToolModal
        open={activeModal === 'backups'}
        title="Old Texture Backups"
        description="Original DDS backups saved from earlier resize runs"
        footer={
          <>
            <span className="text-[11px] text-base-content/60">
              {t(
                'scanner:cleanup.backups_warning',
                'Only remove backups if resized textures look good in game',
              )}
            </span>
            <div className="flex items-center gap-2">
              <button
                type="button"
                className="btn btn-ghost btn-sm"
                onClick={() => setActiveModal(null)}
              >
                {t('common:actions.close', 'Close')}
              </button>
              <button
                type="button"
                className="btn btn-primary btn-sm gap-1.5"
                disabled={
                  !backupSummary ||
                  backupSummary.file_count === 0 ||
                  safeModeActive ||
                  isBusy('delete-backups')
                }
                onClick={() => void handleDeleteBackups()}
              >
                <Trash2 size={14} aria-hidden="true" />
                {backupSummary
                  ? t('scanner:cleanup.delete_size', {
                      size: formatBytes(backupSummary.total_bytes),
                      defaultValue: 'Delete {{size}}',
                    })
                  : t('common:actions.delete', 'Delete')}
              </button>
            </div>
          </>
        }
        onClose={() => setActiveModal(null)}
      >
        <p className="text-xs text-base-content/80 tabular-nums">
          {backupSummary && backupSummary.file_count > 0
            ? `Found ${backupSummary.file_count} backup file(s) using ${formatBytes(backupSummary.total_bytes)}.`
            : 'No old texture backups found.'}
        </p>
      </OptimizerToolModal>

      {/* Empty Folders Modal */}
      <OptimizerToolModal
        open={activeModal === 'empty'}
        title={t('settings:maintenance.clean_empty_title')}
        description={t('settings:maintenance.clean_empty_desc')}
        footer={
          <>
            <span className="text-[11px] text-base-content/60">
              {t('scanner:cleanup.recycle_bin_note', 'Sent safely to Recycle Bin')}
            </span>
            <div className="flex items-center gap-2">
              <button
                type="button"
                className="btn btn-ghost btn-sm"
                onClick={() => setActiveModal(null)}
              >
                {t('common:actions.close', 'Close')}
              </button>
              <button
                type="button"
                className="btn btn-primary btn-sm gap-1.5"
                disabled={selectedEmpty.size === 0 || isBusy('clean-empty')}
                onClick={() => void handleCleanEmpty()}
              >
                <Trash2 size={14} aria-hidden="true" />
                {t('scanner:cleanup.move_to_recycle_bin', {
                  count: selectedEmpty.size,
                  defaultValue: 'Move {{count}} to Recycle Bin',
                })}
              </button>
            </div>
          </>
        }
        onClose={() => setActiveModal(null)}
      >
        <ul className="max-h-80 divide-y divide-base-content/10 overflow-y-auto rounded-lg border border-base-content/10 bg-base-200/20 text-xs">
          {emptyFolders.map((folder) => {
            const checked = selectedEmpty.has(folder.path);
            return (
              <li key={folder.path} className="px-3 py-2">
                <label className="flex cursor-pointer items-center gap-2.5">
                  <input
                    type="checkbox"
                    className="checkbox checkbox-xs checkbox-primary"
                    checked={checked}
                    onChange={() =>
                      setSelectedEmpty((prev) => {
                        const next = new Set(prev);
                        if (next.has(folder.path)) next.delete(folder.path);
                        else next.add(folder.path);
                        return next;
                      })
                    }
                  />
                  <span className="break-all font-mono text-[11px] text-base-content/85">
                    {folder.relative_path}
                  </span>
                </label>
              </li>
            );
          })}
        </ul>
      </OptimizerToolModal>

      {/* FrameAnalysis Dumps Modal */}
      <OptimizerToolModal
        open={activeModal === 'dumps'}
        title={t('settings:maintenance.frame_dumps.title')}
        description={t('settings:maintenance.frame_dumps.desc')}
        headerAction={
          <button
            type="button"
            className="btn btn-outline btn-xs gap-1.5"
            disabled={dumpsQuery.isFetching}
            onClick={() => void dumpsQuery.refetch()}
          >
            <RefreshCw
              size={13}
              className={dumpsQuery.isFetching ? 'animate-spin' : undefined}
              aria-hidden="true"
            />
            {t('settings:diagnostics.actions.rescan', 'Rescan')}
          </button>
        }
        footer={
          <div className="ml-auto">
            <button
              type="button"
              className="btn btn-ghost btn-sm"
              onClick={() => setActiveModal(null)}
            >
              {t('common:actions.close', 'Close')}
            </button>
          </div>
        }
        onClose={() => setActiveModal(null)}
      >
        {dumps.length === 0 ? (
          <p className="py-6 text-center text-xs text-base-content/60">
            {t('settings:maintenance.frame_dumps.empty')}
          </p>
        ) : (
          <ul className="max-h-80 divide-y divide-base-content/10 overflow-y-auto rounded-lg border border-base-content/10 bg-base-200/20 text-xs">
            {dumps.map((dump) => (
              <li
                key={dump.name}
                className="flex flex-wrap items-center justify-between gap-2 px-3 py-2.5"
              >
                <div className="min-w-0">
                  <p className="truncate font-mono text-[11px] font-medium text-base-content">
                    {dump.name}
                  </p>
                  <p className="text-[11px] text-base-content/60 tabular-nums">
                    {t('settings:maintenance.frame_dumps.file_count', { count: dump.file_count })} ·{' '}
                    {formatBytes(dump.size_bytes)}
                  </p>
                </div>
                <button
                  type="button"
                  className="btn btn-outline btn-xs shrink-0 gap-1"
                  disabled={isBusy(`dump:${dump.name}`)}
                  onClick={() => void handleDeleteDump(dump.name)}
                >
                  <Trash2 size={12} aria-hidden="true" />
                  {t('settings:maintenance.frame_dumps.delete')}
                </button>
              </li>
            ))}
          </ul>
        )}
      </OptimizerToolModal>

      {/* Check Larger Mods (DiskTree preview) Modal */}
      <OptimizerToolModal
        open={activeModal === 'large_mods'}
        title="Check Larger Mods"
        description="Explore your biggest mods in a disk tree map, compress folders, or move unused ones to Recycle Bin"
        size="wide"
        headerAction={
          <button
            type="button"
            className="btn btn-outline btn-xs gap-1.5"
            disabled={scanningAll || isBusy('scan-large-mods')}
            onClick={() => void handleScanSpace()}
          >
            <RefreshCw
              size={13}
              className={isBusy('scan-large-mods') ? 'animate-spin' : undefined}
              aria-hidden="true"
            />
            {t('settings:diagnostics.actions.rescan', 'Rescan')}
          </button>
        }
        footer={
          <>
            <span className="text-[11px] text-base-content/60">
              {t(
                'scanner:cleanup.deleted_recycle_bin_note',
                'Deleted mods always go to your Recycle Bin',
              )}
            </span>
            <button
              type="button"
              className="btn btn-ghost btn-sm"
              onClick={() => setActiveModal(null)}
            >
              {t('common:actions.close', 'Close')}
            </button>
          </>
        }
        onClose={() => setActiveModal(null)}
      >
        <SpaceExplorerCard
          gameId={gameId}
          disabled={scanningAll || anyBusy}
          embedded
          externalReport={spaceReport}
          alreadySavedBytes={alreadySavedBytes}
          onReportChange={setSpaceReport}
          onDeletedBytes={(bytes) => setSessionSavedBytes((prev) => prev + bytes)}
        />
      </OptimizerToolModal>
    </div>
  );
}
