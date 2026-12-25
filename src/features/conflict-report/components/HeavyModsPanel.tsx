'use no memo';

import {
  ExternalLink,
  Eye,
  EyeOff,
  Folder,
  FolderOpen,
  HardDrive,
  PowerOff,
  RefreshCw,
  ShieldCheck,
  Sparkles,
} from 'lucide-react';
import { useVirtualizer } from '@tanstack/react-virtual';
import { useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ModThumbnail } from '@/entities/mod';
import { useBulkToggle } from '@/features/mod-runtime/@x/conflict-report';
import {
  commands,
  type GameHeavyModsReportDto,
  type HeavyModSummaryDto,
} from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { buildIgnoredItemKey } from '@/shared/lib/diagnosticsIgnore';
import { formatBytes } from '@/shared/lib/utils/formatters';
import { useToastStore } from '@/shared/ui/toast';
import { useDiagnosticsIgnored } from '../hooks/useDiagnosticsIgnored';
import { joinModsPath, measureVirtualRow } from '../utils/diagnosticsShared';

type TierFilter = 'all' | 'overkill' | 'heavy';
type SortMode = 'vram' | 'savable' | 'name';

interface HeavyModsPanelProps {
  gameId: string;
  modsRoot: string | null;
  report: GameHeavyModsReportDto | undefined;
  isFetching: boolean;
  isError: boolean;
  error: unknown;
  onRefresh: () => Promise<unknown>;
  onOptimizeMod: (absPath: string, recommendedMaxDim?: number) => void;
  onOpenStorageOptimizer: () => void;
}

function formatPeak(dim: number): string {
  if (dim >= 8192) return '8K';
  if (dim >= 4096) return '4K';
  if (dim >= 2048) return '2K';
  if (dim >= 1024) return '1K';
  return `${dim}px`;
}

const HEAVY_MODS_VIRTUALIZE_THRESHOLD = 25;

export function HeavyModsPanel({
  gameId,
  modsRoot,
  report,
  isFetching,
  isError,
  error,
  onRefresh,
  onOptimizeMod,
  onOpenStorageOptimizer,
}: HeavyModsPanelProps) {
  const { t } = useTranslation(['settings', 'preview']);
  const addToast = useToastStore((state) => state.addToast);
  const bulkToggle = useBulkToggle();
  const [busyPath, setBusyPath] = useState<string | null>(null);
  const [tierFilter, setTierFilter] = useState<TierFilter>('all');
  const [sortMode, setSortMode] = useState<SortMode>('vram');
  const [showIgnored, setShowIgnored] = useState(false);
  const { ignoredItems, toggleIgnored } = useDiagnosticsIgnored(gameId);
  const [listScrollEl, setListScrollEl] = useState<HTMLDivElement | null>(null);

  const handleOpenFolder = async (relPath: string) => {
    if (!modsRoot) return;
    try {
      await commands.openInExplorer(gameId, joinModsPath(modsRoot, relPath));
    } catch (err) {
      addToast('error', formatAppError(err));
    }
  };

  const handleDisableMod = async (mod: HeavyModSummaryDto) => {
    if (!modsRoot) return;
    const absPath = joinModsPath(modsRoot, mod.relative_path);
    setBusyPath(mod.relative_path);
    try {
      await bulkToggle.mutateAsync({ gameId, paths: [absPath], enable: false });
      addToast(
        'success',
        t('settings:maintenance.mod_diagnostics.mod_disabled', { folder: mod.relative_path }),
      );
      await onRefresh();
    } catch (err) {
      addToast('error', formatAppError(err));
    } finally {
      setBusyPath(null);
    }
  };

  const handleToggleIgnore = (relPath: string) => {
    toggleIgnored('heavy_mods', relPath);
  };

  const counts = useMemo(() => {
    const mods = report?.heavy_mods ?? [];
    let all = 0;
    let overkill = 0;
    let heavy = 0;
    let ignored = 0;
    for (const mod of mods) {
      const isIgn = ignoredItems.has(buildIgnoredItemKey('heavy_mods', mod.relative_path));
      if (isIgn) {
        ignored += 1;
        if (!showIgnored) continue;
      }
      all += 1;
      if (mod.profile.tier === 'overkill') overkill += 1;
      else heavy += 1;
    }
    return { all, overkill, heavy, ignored };
  }, [report?.heavy_mods, ignoredItems, showIgnored]);

  const visibleMods = useMemo(() => {
    const mods = report?.heavy_mods ?? [];
    return mods
      .filter((mod) => {
        const isIgn = ignoredItems.has(buildIgnoredItemKey('heavy_mods', mod.relative_path));
        if (!showIgnored && isIgn) return false;
        if (tierFilter !== 'all' && mod.profile.tier !== tierFilter) return false;
        return true;
      })
      .sort((a, b) => {
        if (sortMode === 'savable') {
          return b.profile.est_savable_vram_bytes - a.profile.est_savable_vram_bytes;
        }
        if (sortMode === 'name') {
          return a.name.localeCompare(b.name);
        }
        return (
          b.profile.est_vram_bytes +
          b.profile.mesh_buffer_bytes -
          (a.profile.est_vram_bytes + a.profile.mesh_buffer_bytes)
        );
      });
  }, [report?.heavy_mods, ignoredItems, showIgnored, tierFilter, sortMode]);

  const shouldVirtualize = visibleMods.length > HEAVY_MODS_VIRTUALIZE_THRESHOLD;
  // TanStack Virtual exposes imperative methods that React Compiler cannot safely memoize.
  // eslint-disable-next-line react-hooks/incompatible-library
  const rowVirtualizer = useVirtualizer({
    count: visibleMods.length,
    enabled: shouldVirtualize,
    getScrollElement: () => listScrollEl,
    estimateSize: () => 84,
    measureElement: measureVirtualRow,
    overscan: 8,
    initialRect: { width: 0, height: 1_000 },
  });

  const renderModRow = (mod: HeavyModSummaryDto, virtual?: { index: number; start: number }) => {
    const p = mod.profile;
    const isOverkill = p.tier === 'overkill';
    const absPath = modsRoot ? joinModsPath(modsRoot, mod.relative_path) : null;
    const isIgnored = ignoredItems.has(buildIgnoredItemKey('heavy_mods', mod.relative_path));
    const targetDim = p.recommended_max_dim ?? 2048;
    return (
      <li
        key={mod.relative_path}
        data-index={virtual?.index}
        ref={virtual ? rowVirtualizer.measureElement : undefined}
        style={virtual ? { transform: `translateY(${virtual.start}px)` } : undefined}
        className={`${
          virtual
            ? 'absolute left-0 top-0 w-full border-b border-base-content/10 last:border-b-0 '
            : ''
        }flex flex-wrap items-center gap-3 px-3 py-2.5 sm:flex-nowrap ${
          isIgnored ? 'opacity-65' : ''
        }`}
      >
        {absPath ? (
          <ModThumbnail
            gameId={gameId}
            folderPath={absPath}
            sizeClassName="h-12 w-12 shrink-0 rounded-lg border border-base-content/10"
            fallbackIcon={<Folder size={18} className="text-base-content/35" />}
          />
        ) : (
          <div className="flex h-12 w-12 shrink-0 items-center justify-center rounded-lg border border-base-content/10 bg-base-200/60">
            <Folder size={18} className="text-base-content/35" />
          </div>
        )}

        <div className="min-w-0 flex-1 space-y-0.5">
          <div className="flex flex-wrap items-center gap-1.5">
            <span className="truncate font-semibold text-base-content">{mod.name}</span>
            <span
              className={`badge badge-xs font-medium ${
                isIgnored
                  ? 'badge-success badge-soft'
                  : isOverkill
                    ? 'badge-error badge-soft'
                    : 'badge-warning badge-soft'
              }`}
            >
              {isIgnored
                ? t('settings:diagnostics.status.ignored')
                : t(`preview:mod_health.perf.tier.${p.tier}`)}
            </span>
          </div>
          <div className="flex flex-wrap gap-x-1.5 gap-y-0.5 text-[11px] tabular-nums text-base-content/70">
            <span>
              {t('settings:diagnostics.heavy_mods.vram_estimate', {
                size: formatBytes(p.est_vram_bytes, 0),
                defaultValue: 'VRAM ~{{size}}',
              })}
            </span>
            {p.peak_texture_dim > 0 && (
              <span>
                {t('settings:diagnostics.heavy_mods.texture_meta', {
                  peak: formatPeak(p.peak_texture_dim),
                  count: p.texture_count,
                  defaultValue: '· {{peak}} ({{count}} DDS)',
                })}
              </span>
            )}
            {p.mesh_buffer_bytes > 0 && (
              <span>
                {t('settings:diagnostics.heavy_mods.mesh_meta', {
                  size: formatBytes(p.mesh_buffer_bytes, 0),
                  defaultValue: '· Mesh {{size}}',
                })}
              </span>
            )}
            {p.missing_mipmap_count > 0 && (
              <span>
                {t('settings:diagnostics.heavy_mods.no_mip_meta', {
                  count: p.missing_mipmap_count,
                  defaultValue: '· {{count}} no-mip',
                })}
              </span>
            )}
            {p.ini_hook_count > 0 && (
              <span>
                {t('settings:diagnostics.heavy_mods.hooks_meta', {
                  count: p.ini_hook_count,
                  defaultValue: '· {{count}} hooks',
                })}
              </span>
            )}
          </div>
          {p.can_optimize_textures && p.est_savable_vram_bytes > 0 ? (
            <p className="text-[11px] text-success">
              {t('settings:diagnostics.heavy_mods.save_hint', {
                size: formatBytes(p.est_savable_vram_bytes, 0),
                dim: targetDim,
              })}
            </p>
          ) : (
            p.mesh_buffer_bytes > 0 && (
              <p className="text-[11px] text-base-content/55">
                {t('settings:diagnostics.heavy_mods.mesh_hint')}
              </p>
            )
          )}
        </div>

        <div className="flex shrink-0 items-center gap-1">
          {absPath && (
            <>
              <button
                type="button"
                className="btn btn-ghost btn-xs btn-square"
                title={t('settings:maintenance.mod_diagnostics.open_folder')}
                aria-label={t('settings:maintenance.mod_diagnostics.open_folder')}
                onClick={() => void handleOpenFolder(mod.relative_path)}
              >
                <FolderOpen size={13} aria-hidden="true" />
              </button>
              <button
                type="button"
                className="btn btn-outline btn-xs"
                disabled={busyPath === mod.relative_path || bulkToggle.isPending}
                onClick={() => void handleDisableMod(mod)}
              >
                <PowerOff size={12} aria-hidden="true" />
                <span className="hidden sm:inline">
                  {t('settings:maintenance.mod_diagnostics.disable_mod')}
                </span>
              </button>
            </>
          )}
          <button
            type="button"
            className="btn btn-ghost btn-xs btn-square text-base-content/60"
            title={isIgnored ? t('settings:diagnostics.actions.unignore') : 'Ignore mod'}
            aria-label={isIgnored ? t('settings:diagnostics.actions.unignore') : 'Ignore mod'}
            onClick={() => handleToggleIgnore(mod.relative_path)}
          >
            {isIgnored ? (
              <Eye size={13} aria-hidden="true" />
            ) : (
              <EyeOff size={13} aria-hidden="true" />
            )}
          </button>
          {absPath && p.can_optimize_textures && (
            <button
              type="button"
              className="btn btn-primary btn-xs gap-1"
              onClick={() => onOptimizeMod(absPath, targetDim)}
            >
              <Sparkles size={12} aria-hidden="true" />
              {t('settings:diagnostics.heavy_mods.resize_peak', {
                peak: formatPeak(targetDim),
                defaultValue: 'Resize {{peak}}',
              })}
            </button>
          )}
        </div>
      </li>
    );
  };

  if (isError) {
    return (
      <div role="alert" className="alert alert-error py-2 text-xs">
        <span>{formatAppError(error)}</span>
      </div>
    );
  }

  if (isFetching && !report) {
    return (
      <p className="text-xs text-base-content/65">
        {t('settings:diagnostics.heavy_mods.scanning')}
      </p>
    );
  }

  if (!report) {
    return (
      <p className="text-xs text-base-content/65">
        {t('settings:diagnostics.rows.heavy_mods.desc')}
      </p>
    );
  }

  return (
    <div className="space-y-3 text-xs">
      {/* Compact Overview Bar */}
      <div className="flex flex-wrap items-center justify-between gap-2 text-[11px] text-base-content/70">
        <div className="flex flex-wrap items-center gap-x-2.5 gap-y-1 tabular-nums">
          <span>
            {t('settings:diagnostics.heavy_mods.scanned', { count: report.scanned_mod_count })}
          </span>
          <span>·</span>
          <span>
            {t('settings:diagnostics.heavy_mods.vram_estimate', {
              size: formatBytes(report.total_est_vram_bytes, 0),
              defaultValue: 'VRAM ~{{size}}',
            })}
          </span>
          {report.total_savable_vram_bytes > 0 && (
            <>
              <span>·</span>
              <span className="font-medium text-success">
                {t('settings:diagnostics.heavy_mods.savable', {
                  size: formatBytes(report.total_savable_vram_bytes, 0),
                })}
              </span>
            </>
          )}
        </div>
        <button
          type="button"
          className="btn btn-ghost btn-xs shrink-0 gap-1 text-base-content/75 transition-[transform,background-color,color] duration-150 ease-out active:scale-[0.97] motion-reduce:transform-none"
          onClick={onOpenStorageOptimizer}
        >
          <HardDrive size={12} aria-hidden="true" />
          {t('settings:diagnostics.tools.storage_optimizer')}
          <ExternalLink size={11} aria-hidden="true" />
        </button>
      </div>

      {/* Filter & Sort Row */}
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex flex-wrap items-center gap-1">
          {(
            [
              ['all', `All ${counts.all}`],
              ['overkill', `Overkill ${counts.overkill}`],
              ['heavy', `Heavy ${counts.heavy}`],
            ] as const
          ).map(([value, label]) => (
            <button
              key={value}
              type="button"
              onClick={() => setTierFilter(value)}
              className={`rounded-md px-2.5 py-1 text-[11px] font-medium transition-colors ${
                tierFilter === value
                  ? 'bg-base-content/12 text-base-content'
                  : 'text-base-content/55 hover:bg-base-content/6 hover:text-base-content/80'
              }`}
            >
              {label}
            </button>
          ))}
          {counts.ignored > 0 && (
            <button
              type="button"
              className="btn btn-ghost btn-xs text-[11px] text-base-content/60"
              onClick={() => setShowIgnored((prev) => !prev)}
            >
              {showIgnored ? 'Hide ignored' : `Show ignored (${counts.ignored})`}
            </button>
          )}
        </div>

        <select
          className="select select-xs bg-base-200/50 text-[11px]"
          aria-label="Sort heavy mods"
          value={sortMode}
          onChange={(event) => setSortMode(event.target.value as SortMode)}
        >
          <option value="vram">
            {t('settings:diagnostics.heavy_mods.sort_vram', 'Sort: VRAM')}
          </option>
          <option value="savable">
            {t('settings:diagnostics.heavy_mods.sort_savable', 'Sort: Savable')}
          </option>
          <option value="name">
            {t('settings:diagnostics.heavy_mods.sort_name', 'Sort: Name')}
          </option>
        </select>
      </div>

      {visibleMods.length === 0 ? (
        <div className="flex items-center gap-2 rounded-lg border border-success/25 bg-success/5 px-3 py-3 text-success">
          <ShieldCheck size={15} aria-hidden="true" />
          <span>
            {report.heavy_mods.length === 0
              ? t('settings:diagnostics.heavy_mods.clean')
              : 'No matching mods. Try another filter'}
          </span>
        </div>
      ) : shouldVirtualize ? (
        <div
          ref={setListScrollEl}
          className="max-h-[55vh] overflow-y-auto rounded-lg border border-base-content/10 bg-base-200/20"
        >
          <ul className="relative w-full" style={{ height: `${rowVirtualizer.getTotalSize()}px` }}>
            {rowVirtualizer.getVirtualItems().map((virtualRow) => {
              const mod = visibleMods[virtualRow.index];
              return mod
                ? renderModRow(mod, { index: virtualRow.index, start: virtualRow.start })
                : null;
            })}
          </ul>
        </div>
      ) : (
        <ul className="max-h-[55vh] divide-y divide-base-content/10 overflow-y-auto rounded-lg border border-base-content/10 bg-base-200/20">
          {visibleMods.map((mod) => renderModRow(mod))}
        </ul>
      )}
    </div>
  );
}

export function HeavyModsScanButton({
  gameId,
  isFetching,
  onScan,
}: {
  gameId: string | null;
  isFetching: boolean;
  onScan: () => void;
}) {
  const { t } = useTranslation(['settings']);
  return (
    <button
      type="button"
      className="btn btn-outline btn-sm shrink-0 gap-1.5 whitespace-nowrap"
      disabled={!gameId || isFetching}
      onClick={onScan}
    >
      <RefreshCw size={14} aria-hidden="true" className={isFetching ? 'animate-spin' : undefined} />
      {isFetching
        ? t('settings:diagnostics.actions.checking')
        : t('settings:maintenance.mod_diagnostics.scan')}
    </button>
  );
}
