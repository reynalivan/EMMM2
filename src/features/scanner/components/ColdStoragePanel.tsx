import { useEffect, useMemo, useRef, useState } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import {
  Archive,
  ArchiveRestore,
  ChevronDown,
  Loader2,
  Play,
  RefreshCw,
  Settings2,
  ShieldAlert,
} from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { ModThumbnail } from '@/entities/mod';
import { useSettings } from '@/entities/settings';
import { commands } from '@/shared/api/tauri/bindings';
import type {
  ColdCompressionPreset,
  ColdStorageActionResultDto,
  ColdStorageOverviewDto,
} from '@/shared/api/tauri/bindings.gen';
import { formatAppError } from '@/shared/lib/appError';
import { publishQueryInvalidations, publishQueryScopes } from '@/shared/lib/queryRefresh';
import { formatBytes } from '@/shared/lib/utils/formatters';
import VirtualList from '@/shared/ui/components/ui/VirtualList';
import { toast } from '@/shared/ui/toast';
import { useColdStorageProgress } from '../hooks/useColdStorageProgress';

interface ColdStoragePanelProps {
  gameId: string;
}

type ArchiveTab = 'ready' | 'archived';

const IDLE_DAY_OPTIONS = [0, 7, 14, 30, 90] as const;
const MIN_SIZE_MB_OPTIONS = [0, 50, 100, 250] as const;
const BYTES_PER_MB = 1024 * 1024;
const LIST_ROW_HEIGHT_PX = 56;

export function ColdStoragePanel({ gameId }: ColdStoragePanelProps) {
  const { t } = useTranslation(['scanner', 'common', 'settings']);
  const queryClient = useQueryClient();
  const { settings, saveSettingsAsync } = useSettings();
  const [savingSettings, setSavingSettings] = useState(false);
  const safeModeActive = Boolean(settings?.safety?.runtime_safe_mode_by_game?.[gameId]);
  const coldCfg = settings?.cold_storage ?? {
    enabled: false,
    idle_days: 30,
    auto_sweep_minutes: 60,
  };
  const [activeTab, setActiveTab] = useState<ArchiveTab>('ready');
  const [selectedIdleDays, setSelectedIdleDays] = useState<number | null>(null);
  const [minSizeMb, setMinSizeMb] = useState<number>(0);
  const [compressionPreset, setCompressionPreset] = useState<ColdCompressionPreset>('zstd');
  const minIdleDays: number = selectedIdleDays ?? coldCfg.idle_days ?? 30;
  const idleDayOptions = useMemo(() => {
    const base: number[] = [...IDLE_DAY_OPTIONS];
    if (!base.includes(minIdleDays)) {
      base.push(minIdleDays);
      base.sort((a, b) => a - b);
    }
    return base;
  }, [minIdleDays]);
  const [selectedIds, setSelectedIds] = useState<Set<string>>(new Set());
  const { progress, clearProgress } = useColdStorageProgress(gameId);

  const gameIdRef = useRef(gameId);
  useEffect(() => {
    gameIdRef.current = gameId;
    setSelectedIds(new Set());
    setSelectedIdleDays(null);
    setMinSizeMb(0);
    setActiveTab('ready');
  }, [gameId]);

  const {
    data: overview,
    isLoading,
    isFetching,
    error,
    refetch,
  } = useQuery<ColdStorageOverviewDto>({
    queryKey: ['cold-storage', gameId, minIdleDays],
    queryFn: () => commands.coldStorageGetOverview(gameId, minIdleDays),
    staleTime: 15_000,
  });

  const candidates = useMemo(() => {
    const minBytes = minSizeMb * BYTES_PER_MB;
    const list = (overview?.candidates ?? []).filter((item) => item.sizeBytes >= minBytes);
    return safeModeActive ? list.filter((item) => item.isSafe) : list;
  }, [minSizeMb, overview, safeModeActive]);

  const archives = useMemo(() => {
    const list = overview?.archives ?? [];
    return safeModeActive ? list.filter((item) => item.isSafe) : list;
  }, [overview, safeModeActive]);

  const hiddenCount = safeModeActive
    ? (overview?.candidates ?? []).filter((c) => !c.isSafe).length +
      (overview?.archives ?? []).filter((a) => !a.isSafe).length
    : 0;

  const candidateTotalBytes = useMemo(
    () => candidates.reduce((total, item) => total + item.sizeBytes, 0),
    [candidates],
  );

  useEffect(() => {
    const visibleIds = new Set(candidates.map((item) => item.modId));
    setSelectedIds((prev) => {
      if (prev.size === 0) return prev;
      let changed = false;
      const next = new Set<string>();
      for (const id of prev) {
        if (visibleIds.has(id)) {
          next.add(id);
        } else {
          changed = true;
        }
      }
      return changed ? next : prev;
    });
  }, [candidates]);

  const selectedBytes = useMemo(() => {
    let total = 0;
    for (const item of candidates) {
      if (selectedIds.has(item.modId)) total += item.sizeBytes;
    }
    return total;
  }, [candidates, selectedIds]);

  const handleArchiveResult = (result: ColdStorageActionResultDto, submittedGameId: string) => {
    if (gameIdRef.current === submittedGameId) {
      setSelectedIds(new Set());
    }
    if (result.failed > 0) {
      toast.warning(
        t('scanner:cold_storage.compress_partial', {
          processed: result.processed,
          failed: result.failed,
        }),
      );
    } else if (result.processed === 0) {
      toast.info(t('scanner:cold_storage.no_candidates'));
    } else {
      toast.success(
        t('scanner:cold_storage.compress_success', {
          count: result.processed,
          size: formatBytes(result.reclaimedBytes),
        }),
      );
    }
    void publishQueryInvalidations(queryClient, [['cold-storage', submittedGameId]], 'active');
    if (result.processed > 0) {
      void publishQueryScopes(
        queryClient,
        [
          'workspaceViewModel',
          'folderStructure',
          'objectRows',
          'objectCounts',
          'dashboard',
          'collectionRuntime',
        ],
        'active',
      );
    }
  };

  const compressMutation = useMutation({
    mutationFn: ({ modIds, targetGameId }: { modIds: string[]; targetGameId: string }) =>
      commands.coldStorageCompressMods(targetGameId, modIds, compressionPreset),
    onSuccess: (result, vars) => handleArchiveResult(result, vars.targetGameId),
    onError: (err: unknown) => {
      toast.error(t('scanner:cold_storage.compress_failed', { error: formatAppError(err) }));
    },
    onSettled: clearProgress,
  });

  const restoreMutation = useMutation({
    mutationFn: ({
      modId,
      enableAfter,
      targetGameId,
    }: {
      modId: string;
      enableAfter: boolean;
      targetGameId: string;
    }) => commands.coldStorageRestoreMod(targetGameId, modId, enableAfter),
    onSuccess: (_, vars) => {
      toast.success(
        vars.enableAfter
          ? t('scanner:cold_storage.restore_enable_success')
          : t('scanner:cold_storage.restore_success'),
      );
      void publishQueryInvalidations(queryClient, [['cold-storage', vars.targetGameId]], 'active');
      void publishQueryScopes(
        queryClient,
        [
          'workspaceViewModel',
          'folderStructure',
          'objectRows',
          'objectCounts',
          'dashboard',
          'collectionRuntime',
        ],
        'active',
      );
    },
    onError: (err) => {
      toast.error(t('scanner:cold_storage.restore_failed', { error: formatAppError(err) }));
    },
  });

  const sweepMutation = useMutation({
    mutationFn: (targetGameId: string) => commands.coldStorageSweepNow(targetGameId),
    onSuccess: (result, targetGameId) => handleArchiveResult(result, targetGameId),
    onError: (err: unknown) => {
      toast.error(t('scanner:cold_storage.compress_failed', { error: formatAppError(err) }));
    },
    onSettled: clearProgress,
  });

  const persistColdConfig = async (patch: Partial<typeof coldCfg>) => {
    if (!settings || savingSettings) return;
    setSavingSettings(true);
    try {
      await saveSettingsAsync({
        ...settings,
        cold_storage: {
          ...coldCfg,
          ...patch,
        },
      });
    } catch (err) {
      toast.error(
        t('settings:maintenance.cold_storage_save_failed', { error: formatAppError(err) }),
      );
    } finally {
      setSavingSettings(false);
    }
  };

  const toggleSelection = (modId: string) => {
    setSelectedIds((prev) => {
      const next = new Set(prev);
      if (next.has(modId)) next.delete(modId);
      else next.add(modId);
      return next;
    });
  };

  const toggleSelectAll = () => {
    if (selectedIds.size === candidates.length) {
      setSelectedIds(new Set());
    } else {
      setSelectedIds(new Set(candidates.map((c) => c.modId)));
    }
  };

  const isBusy = compressMutation.isPending || restoreMutation.isPending || sweepMutation.isPending;

  return (
    <div className="space-y-4">
      <header className="flex flex-wrap items-start justify-between gap-3">
        <div className="space-y-0.5">
          <h1 className="text-base font-semibold text-base-content">
            {t('scanner:optimizer.view_archive', 'Archive')}
          </h1>
          <p className="text-xs text-base-content/65">
            {t(
              'scanner:cold_storage.panel_desc',
              'Compress unused mods to save space. Restore them anytime in one click',
            )}
          </p>
        </div>

        <details className="dropdown dropdown-end">
          <summary className="btn btn-outline btn-sm gap-1.5">
            <Settings2 size={14} aria-hidden="true" />
            {t('scanner:cold_storage.settings', 'Settings')}
            <ChevronDown size={13} aria-hidden="true" />
          </summary>
          <div className="dropdown-content z-20 mt-1.5 w-72 space-y-3 rounded-xl border border-base-content/10 bg-base-100 p-4 text-xs shadow-md">
            <label className="flex cursor-pointer items-center justify-between gap-2">
              <span className="text-base-content/85">{t('scanner:cold_storage.auto_sweep')}</span>
              <input
                type="checkbox"
                className="toggle toggle-primary toggle-xs"
                checked={coldCfg.enabled}
                disabled={!settings || savingSettings}
                onChange={(event) => void persistColdConfig({ enabled: event.target.checked })}
              />
            </label>
            <button
              type="button"
              className="btn btn-outline btn-xs w-full gap-1.5"
              disabled={isBusy || savingSettings}
              onClick={() => sweepMutation.mutate(gameId)}
            >
              {sweepMutation.isPending ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
              ) : (
                <Archive className="h-3.5 w-3.5" aria-hidden="true" />
              )}
              {t('scanner:cold_storage.sweep_now')}
            </button>
            <label className="flex flex-col gap-1">
              <span className="text-base-content/65">
                {t('scanner:cold_storage.idle_filter_label')}
              </span>
              <select
                className="select select-bordered select-xs w-full"
                aria-label={t('scanner:cold_storage.idle_filter_label')}
                disabled={savingSettings}
                value={minIdleDays}
                onChange={(event) => {
                  const nextDays = Number(event.target.value);
                  setSelectedIds(new Set());
                  setSelectedIdleDays(nextDays);
                  void persistColdConfig({ idle_days: nextDays });
                }}
              >
                {idleDayOptions.map((days) => (
                  <option key={days} value={days}>
                    {days === 0
                      ? t('scanner:cold_storage.idle_any')
                      : t('scanner:cold_storage.idle_days', { count: days })}
                  </option>
                ))}
              </select>
            </label>
            <label className="flex flex-col gap-1">
              <span className="text-base-content/65">
                {t('scanner:cold_storage.min_size_label')}
              </span>
              <select
                className="select select-bordered select-xs w-full"
                aria-label={t('scanner:cold_storage.min_size_label')}
                value={minSizeMb}
                onChange={(event) => {
                  setSelectedIds(new Set());
                  setMinSizeMb(Number(event.target.value));
                }}
              >
                {MIN_SIZE_MB_OPTIONS.map((size) => (
                  <option key={size} value={size}>
                    {size === 0
                      ? t('scanner:cold_storage.min_size_any')
                      : t('scanner:cold_storage.min_size_mb', { size })}
                  </option>
                ))}
              </select>
            </label>
            <label className="flex flex-col gap-1">
              <span className="text-base-content/65">{t('scanner:cold_storage.preset_label')}</span>
              <select
                className="select select-bordered select-xs w-full"
                aria-label={t('scanner:cold_storage.preset_label')}
                value={compressionPreset}
                onChange={(event) =>
                  setCompressionPreset(event.target.value as ColdCompressionPreset)
                }
              >
                <option value="fast">{t('scanner:cold_storage.preset_fast')}</option>
                <option value="max">{t('scanner:cold_storage.preset_max')}</option>
                <option value="zstd">{t('scanner:cold_storage.preset_zstd')}</option>
              </select>
            </label>
          </div>
        </details>
      </header>

      {hiddenCount > 0 && (
        <div className="flex items-center gap-2 rounded-lg border border-warning/30 bg-warning/5 px-3 py-2 text-xs text-warning">
          <ShieldAlert className="h-4 w-4 shrink-0" aria-hidden="true" />
          <span>{t('scanner:cold_storage.safe_mode_hidden', { count: hiddenCount })}</span>
        </div>
      )}

      {/* Simple single-line summary */}
      <div className="flex flex-wrap items-center gap-x-4 gap-y-1 text-xs text-base-content/70 tabular-nums">
        <span>
          {t('scanner:cold_storage.summary_ready', 'Ready to archive:')}{' '}
          <strong className="font-semibold text-base-content">
            {candidates.length} ({formatBytes(candidateTotalBytes)})
          </strong>
        </span>
        <span>
          {t('scanner:cold_storage.summary_saved', 'Already saved:')}{' '}
          <strong className="font-semibold text-success">
            {formatBytes(overview?.totalReclaimedBytes ?? 0)}
          </strong>
        </span>
      </div>

      {isBusy && progress && progress.total > 0 && (
        <div className="rounded-xl border border-base-content/10 bg-base-200/30 p-3 text-xs">
          <div className="mb-1.5 flex items-center justify-between gap-2">
            <span className="truncate text-base-content/80">
              {t('scanner:cold_storage.progress_label')}:{' '}
              <span className="font-mono">{progress.modName}</span>
            </span>
            <span className="shrink-0 font-mono tabular-nums text-base-content/65">
              {progress.current} / {progress.total}
            </span>
          </div>
          <progress
            className="progress progress-primary h-1.5 w-full"
            value={progress.current}
            max={progress.total}
          />
        </div>
      )}

      {/* Clean segmented tab + local Check button */}
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div
          role="tablist"
          aria-label={t('scanner:cold_storage.views_label', 'Archive views')}
          className="flex gap-1"
        >
          <button
            type="button"
            role="tab"
            aria-selected={activeTab === 'ready'}
            className={`rounded-md px-3 py-1.5 text-xs font-medium tabular-nums transition-[transform,background-color,color] duration-150 ease-out active:scale-[0.97] motion-reduce:transform-none ${
              activeTab === 'ready'
                ? 'bg-base-content/12 text-base-content'
                : 'text-base-content/60 hover:bg-base-content/6 hover:text-base-content'
            }`}
            onClick={() => setActiveTab('ready')}
          >
            {t('scanner:cold_storage.tab_ready', {
              count: candidates.length,
              defaultValue: 'Ready ({{count}})',
            })}
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={activeTab === 'archived'}
            className={`rounded-md px-3 py-1.5 text-xs font-medium tabular-nums transition-[transform,background-color,color] duration-150 ease-out active:scale-[0.97] motion-reduce:transform-none ${
              activeTab === 'archived'
                ? 'bg-base-content/12 text-base-content'
                : 'text-base-content/60 hover:bg-base-content/6 hover:text-base-content'
            }`}
            onClick={() => setActiveTab('archived')}
          >
            {t('scanner:cold_storage.tab_archived', {
              count: archives.length,
              defaultValue: 'Archived ({{count}})',
            })}
          </button>
        </div>

        <button
          type="button"
          className="btn btn-outline btn-xs gap-1.5"
          disabled={isFetching}
          onClick={() => void refetch()}
        >
          <RefreshCw
            className={`h-3.5 w-3.5 ${isFetching ? 'animate-spin' : ''}`}
            aria-hidden="true"
          />
          {t('scanner:cold_storage.refresh')}
        </button>
      </div>

      {error && (
        <div className="alert alert-error text-sm" role="alert">
          <span>{formatAppError(error)}</span>
        </div>
      )}

      {isLoading ? (
        <div className="flex items-center justify-center gap-2 py-12 text-sm text-base-content/60">
          <Loader2 className="h-4 w-4 animate-spin" aria-hidden="true" />
          {t('common:status.loading')}
        </div>
      ) : activeTab === 'ready' ? (
        <section className="overflow-hidden rounded-xl border border-base-content/10 bg-base-200/20">
          <div className="flex flex-wrap items-center justify-between gap-2 border-b border-base-content/10 bg-base-200/35 px-4 py-2.5 text-xs">
            <div className="flex items-center gap-3">
              {candidates.length > 0 && (
                <button type="button" className="btn btn-ghost btn-xs" onClick={toggleSelectAll}>
                  {selectedIds.size === candidates.length
                    ? t('scanner:cold_storage.clear_selection')
                    : t('scanner:cold_storage.select_all')}
                </button>
              )}
              {selectedIds.size > 0 && (
                <span className="text-[11px] tabular-nums text-base-content/65">
                  {t('scanner:cold_storage.selected_with_size', {
                    count: selectedIds.size,
                    size: formatBytes(selectedBytes),
                    defaultValue: '{{count}} selected ({{size}})',
                  })}
                </span>
              )}
            </div>
            <button
              type="button"
              className="btn btn-primary btn-xs gap-1.5"
              disabled={selectedIds.size === 0 || isBusy}
              onClick={() => {
                const visibleIds = new Set(candidates.map((item) => item.modId));
                const modIds = Array.from(selectedIds).filter((id) => visibleIds.has(id));
                if (modIds.length === 0) return;
                compressMutation.mutate({ modIds, targetGameId: gameId });
              }}
            >
              <Archive className="h-3.5 w-3.5" aria-hidden="true" />
              {t('scanner:cold_storage.compress_selected', { count: selectedIds.size })}
            </button>
          </div>

          {candidates.length === 0 ? (
            <div className="space-y-2.5 px-4 py-10 text-center text-xs text-base-content/65">
              <p>
                {minIdleDays > 0 || minSizeMb > 0
                  ? `No disabled mods match current filter (idle ≥ ${minIdleDays}d${minSizeMb > 0 ? `, ≥ ${minSizeMb} MB` : ''})`
                  : t('scanner:cold_storage.no_candidates')}
              </p>
              {(minIdleDays > 0 || minSizeMb > 0) && (
                <button
                  type="button"
                  className="btn btn-outline btn-xs"
                  onClick={() => {
                    setSelectedIds(new Set());
                    setSelectedIdleDays(0);
                    setMinSizeMb(0);
                  }}
                >
                  {t('scanner:cold_storage.search_any_idle', 'Search all disabled mods (Any idle)')}
                </button>
              )}
            </div>
          ) : (
            <VirtualList
              items={candidates}
              getItemKey={(item) => item.modId}
              estimateSize={() => LIST_ROW_HEIGHT_PX}
              overscan={8}
              ariaLabel={t('scanner:cold_storage.candidates_title')}
              className="max-h-[58vh]"
              contentClassName="divide-y divide-base-content/10"
              renderItem={(item) => (
                <div className="flex h-[56px] items-center justify-between gap-3 px-4 py-2">
                  <label className="flex min-w-0 flex-1 cursor-pointer items-center gap-3">
                    <input
                      type="checkbox"
                      className="checkbox checkbox-xs checkbox-primary"
                      checked={selectedIds.has(item.modId)}
                      onChange={() => toggleSelection(item.modId)}
                    />
                    <ModThumbnail
                      gameId={gameId}
                      folderPath={item.folderPath}
                      sizeClassName="h-9 w-9"
                    />
                    <div className="min-w-0">
                      <div className="truncate text-xs font-medium text-base-content">
                        {item.modName}
                      </div>
                      <div className="truncate text-[11px] text-base-content/60">
                        {t('scanner:cold_storage.idle_badge', { count: item.idleDays })}
                      </div>
                    </div>
                  </label>
                  <span className="shrink-0 font-mono text-xs tabular-nums text-base-content/75">
                    {formatBytes(item.sizeBytes)}
                  </span>
                </div>
              )}
            />
          )}
        </section>
      ) : (
        <section className="overflow-hidden rounded-xl border border-base-content/10 bg-base-200/20">
          {archives.length === 0 ? (
            <p className="px-4 py-10 text-center text-xs text-base-content/60">
              {t('scanner:cold_storage.no_archives')}
            </p>
          ) : (
            <VirtualList
              items={archives}
              getItemKey={(item) => item.modId}
              estimateSize={() => LIST_ROW_HEIGHT_PX}
              overscan={8}
              ariaLabel={t('scanner:cold_storage.archives_title')}
              className="max-h-[58vh]"
              contentClassName="divide-y divide-base-content/10"
              renderItem={(item) => {
                const saved = Math.max(0, item.originalBytes - item.compressedBytes);
                const ratioPct =
                  item.originalBytes > 0 ? Math.round((saved / item.originalBytes) * 100) : 0;
                return (
                  <div className="flex h-[56px] items-center justify-between gap-3 px-4 py-2">
                    <div className="min-w-0">
                      <div className="flex items-center gap-1.5">
                        <span className="truncate text-xs font-medium text-base-content">
                          {item.modName}
                        </span>
                        {ratioPct > 0 && (
                          <span className="badge badge-success badge-soft badge-xs font-mono tabular-nums">
                            -{ratioPct}%
                          </span>
                        )}
                      </div>
                      <div className="truncate text-[11px] tabular-nums text-base-content/60">
                        {t('scanner:cold_storage.size_ratio', {
                          compressed: formatBytes(item.compressedBytes),
                          original: formatBytes(item.originalBytes),
                          defaultValue: '{{compressed}} of {{original}}',
                        })}{' '}
                        ({t('scanner:cold_storage.saved_label', { size: formatBytes(saved) })})
                      </div>
                    </div>
                    <div className="flex shrink-0 items-center gap-1.5">
                      <button
                        type="button"
                        className="btn btn-outline btn-xs gap-1"
                        disabled={isBusy}
                        onClick={() =>
                          restoreMutation.mutate({
                            modId: item.modId,
                            enableAfter: false,
                            targetGameId: gameId,
                          })
                        }
                      >
                        <ArchiveRestore className="h-3.5 w-3.5" aria-hidden="true" />
                        {t('scanner:cold_storage.restore')}
                      </button>
                      <button
                        type="button"
                        className="btn btn-ghost btn-xs gap-1 text-base-content/75"
                        disabled={isBusy}
                        onClick={() =>
                          restoreMutation.mutate({
                            modId: item.modId,
                            enableAfter: true,
                            targetGameId: gameId,
                          })
                        }
                      >
                        <Play className="h-3 w-3" aria-hidden="true" />
                        {t('scanner:cold_storage.restore_enable')}
                      </button>
                    </div>
                  </div>
                );
              }}
            />
          )}
        </section>
      )}
    </div>
  );
}
