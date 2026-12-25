import {
  CheckCircle2,
  Loader2,
  RefreshCw,
  RotateCcw,
  ShieldAlert,
  Sparkles,
  Square,
} from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useSettings } from '@/entities/settings';
import { commands } from '@/shared/api/tauri/bindings';
import type { IniDdsRemapGroupDto } from '@/shared/api/tauri/bindings.gen';
import { formatAppError } from '@/shared/lib/appError';
import { formatBytes } from '@/shared/lib/utils/formatters';
import {
  ChecklistGroup,
  StatusChecklistRow as ChecklistRow,
  type ChecklistRowStatus as RowStatus,
} from '@/shared/ui/components/ui/StatusChecklistRow';
import { toast } from '@/shared/ui/toast';
import { OptimizerToolModal } from './optimize/OptimizerToolModal';
import {
  countActionableTextures,
  filterInternalAssetGroups,
  PREVIEW_DIM_OPTIONS,
  sumActionableTextureBytes,
  TEXTURE_DIM_OPTIONS,
} from './optimize/optimizeModel';
import { useOptimizeRunner } from './optimize/useOptimizeRunner';

type ToolModalId = 'textures' | 'internal' | 'previews' | 'ini_refs' | null;

interface OptimizePanelProps {
  gameId: string;
  modPath: string;
}

export function OptimizePanel({ gameId, modPath }: OptimizePanelProps) {
  const { t } = useTranslation(['scanner', 'common', 'settings']);
  const { settings } = useSettings();
  const safeModeActive = Boolean(settings?.safety?.runtime_safe_mode_by_game?.[gameId]);
  const [activeModal, setActiveModal] = useState<ToolModalId>(null);
  const [scanningId, setScanningId] = useState<ToolModalId>(null);
  const [scanningAll, setScanningAll] = useState(false);
  const [checksDone, setChecksDone] = useState(0);
  const [hasScanned, setHasScanned] = useState(false);
  const [iniRefs, setIniRefs] = useState<IniDdsRemapGroupDto[] | null>(null);
  const [iniRefsError, setIniRefsError] = useState<string | null>(null);
  const contextGenerationRef = useRef(0);
  const TOTAL_CHECKS = 4;

  const runner = useOptimizeRunner({ gameId, modPath, safeModeActive });
  const busy = runner.isScanning || runner.isRunning || runner.isRestoring || scanningAll;

  useEffect(() => {
    contextGenerationRef.current += 1;
    setActiveModal(null);
    setScanningId(null);
    setScanningAll(false);
    setChecksDone(0);
    setHasScanned(false);
    setIniRefs(null);
    setIniRefsError(null);
  }, [gameId, modPath]);

  const internalSummary = runner.scanResults?.internal
    ? filterInternalAssetGroups(runner.scanResults.internal, safeModeActive)
    : null;
  const actionableTextureBytes = sumActionableTextureBytes(
    runner.scanResults?.textures,
    runner.skipLinearMaps,
  );
  const actionableTextureCount = countActionableTextures(
    runner.scanResults?.textures,
    runner.skipLinearMaps,
  );
  const skippedTextureCount = runner.scanResults?.textures
    ? Math.max(0, runner.scanResults.textures.total_found - actionableTextureCount)
    : 0;
  const previewCount = runner.scanResults?.previews?.total_candidates ?? 0;
  const previewBytes = runner.scanResults?.previews?.total_bytes_before ?? 0;
  const previewPercent =
    runner.previewProgress && runner.previewProgress.total > 0
      ? Math.round((runner.previewProgress.processed / runner.previewProgress.total) * 100)
      : 0;

  const iniRefsTotalBytes = iniRefs
    ? iniRefs.reduce((sum, group) => sum + group.reclaimableBytes, 0)
    : 0;

  const scanTool = async (id: Exclude<ToolModalId, null>) => {
    const generation = contextGenerationRef.current;
    setScanningId(id);
    try {
      if (id === 'textures' || id === 'internal' || id === 'previews') {
        await runner.scanSingleTask(id);
        return;
      }
      setIniRefsError(null);
      try {
        const next = await commands.dupPreviewIniDdsRefs(gameId, modPath);
        if (contextGenerationRef.current !== generation) return;
        setIniRefs(next);
      } catch (err) {
        if (contextGenerationRef.current !== generation) return;
        const msg = formatAppError(err);
        setIniRefsError(msg);
        toast.error(msg);
      }
    } finally {
      if (contextGenerationRef.current === generation) {
        setScanningId(null);
      }
    }
  };

  const handleScanAll = async () => {
    const generation = contextGenerationRef.current;
    setScanningAll(true);
    setHasScanned(true);
    setChecksDone(0);
    const track = (task: Promise<unknown>) =>
      task.finally(() => {
        if (contextGenerationRef.current === generation) {
          setChecksDone((count) => count + 1);
        }
      });
    try {
      await Promise.allSettled([
        track(runner.scanSingleTask('textures')),
        track(runner.scanSingleTask('internal')),
        track(runner.scanSingleTask('previews')),
        track(scanTool('ini_refs')),
      ]);
    } finally {
      if (contextGenerationRef.current === generation) {
        setScanningAll(false);
      }
    }
  };

  const texturesStatus: RowStatus = runner.scanResults?.errors.textures
    ? 'error'
    : runner.scanResults?.textures
      ? actionableTextureCount > 0
        ? 'warn'
        : 'ok'
      : 'idle';
  const internalStatus: RowStatus = runner.scanResults?.errors.internal
    ? 'error'
    : internalSummary
      ? internalSummary.eligibleGroups.length > 0
        ? 'warn'
        : 'ok'
      : 'idle';
  const previewsStatus: RowStatus = runner.scanResults?.errors.previews
    ? 'error'
    : runner.scanResults?.previews
      ? previewCount > 0
        ? 'warn'
        : 'ok'
      : 'idle';
  const iniRefsStatus: RowStatus = iniRefsError
    ? 'error'
    : iniRefs
      ? iniRefs.length > 0
        ? 'warn'
        : 'ok'
      : 'idle';
  const scanPercent = Math.round((checksDone / TOTAL_CHECKS) * 100);
  const needReviewCount = [texturesStatus, internalStatus, previewsStatus, iniRefsStatus].filter(
    (status) => status === 'warn',
  ).length;
  const totalPotentialBytes =
    actionableTextureBytes +
    (internalSummary?.totalWastedBytes ?? 0) +
    previewBytes +
    iniRefsTotalBytes;
  const showResults = hasScanned || Boolean(runner.scanResults) || Boolean(iniRefs);

  return (
    <div className="space-y-4">
      <header className="flex flex-wrap items-start justify-between gap-3">
        <div className="space-y-1">
          <h1 className="text-base font-semibold text-base-content">
            {t('scanner:optimizer.view_optimize', 'Optimize')}
          </h1>
          <p className="text-xs text-base-content/65">
            {t(
              'scanner:optimizer.optimize.panel_desc',
              'Shrink heavy textures, preview images, and duplicate internal assets safely',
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
          disabled={busy}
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
        </div>
      )}

      {safeModeActive && (
        <div className="flex items-center gap-2 rounded-lg border border-warning/30 bg-warning/5 px-3 py-2 text-xs text-warning">
          <ShieldAlert className="h-4 w-4 shrink-0" aria-hidden="true" />
          <span>{t('scanner:optimizer.optimize.safe_mode_note')}</span>
        </div>
      )}

      {runner.isRunning && runner.runProgress && (
        <div className="rounded-xl border border-base-content/10 bg-base-200/30 p-3.5 text-xs space-y-2">
          <div className="flex items-center justify-between gap-2 font-medium">
            <span className="flex items-center gap-2">
              <Loader2 className="h-3.5 w-3.5 animate-spin text-primary" aria-hidden="true" />
              {t(`scanner:optimizer.optimize.${runner.runProgress.task}.phase_label`)}
            </span>
            <div className="flex items-center gap-2">
              {runner.runProgress.task === 'previews' && runner.previewProgress && (
                <span className="font-mono tabular-nums">{previewPercent}%</span>
              )}
              <button
                type="button"
                className="btn btn-error btn-outline btn-xs gap-1"
                onClick={() => void runner.handleCancel()}
              >
                <Square className="h-3 w-3" aria-hidden="true" />
                {t('scanner:extract.action_stop', 'Stop')}
              </button>
            </div>
          </div>
          {runner.runProgress.task === 'previews' && runner.previewProgress ? (
            <progress
              className="progress progress-primary h-1.5 w-full"
              value={previewPercent}
              max={100}
            />
          ) : (
            <progress className="progress progress-primary h-1.5 w-full" />
          )}
        </div>
      )}

      {runner.resultLines.length > 0 && (
        <div className="rounded-xl border border-success/25 bg-success/[0.06] px-4 py-3 text-xs space-y-1">
          <div className="flex items-center gap-1.5 font-medium text-success">
            <CheckCircle2 className="h-4 w-4" aria-hidden="true" />
            {t('scanner:optimizer.optimize.done_summary')}
          </div>
          {runner.resultLines.map((line) => (
            <p key={line} className="pl-5 text-base-content/80">
              {line}
            </p>
          ))}
        </div>
      )}

      <ChecklistGroup title={t('scanner:optimizer.optimize.section_title', 'Asset optimization')}>
        <ChecklistRow
          status={texturesStatus}
          loading={scanningId === 'textures'}
          title={t('scanner:optimizer.optimize.textures.title')}
          detail={
            texturesStatus === 'error'
              ? (runner.scanResults?.errors.textures ?? 'Scan failed')
              : texturesStatus === 'ok'
                ? 'No oversized DDS textures found'
                : 'Shrink 4K/8K textures to save disk space and VRAM (backup kept)'
          }
          badge={
            texturesStatus === 'warn'
              ? `${actionableTextureCount} files · ${formatBytes(actionableTextureBytes)}`
              : undefined
          }
          actionLabel={texturesStatus === 'warn' ? 'Review' : 'Scan'}
          onAction={() => {
            if (texturesStatus === 'warn') setActiveModal('textures');
            else void scanTool('textures');
          }}
          onRowClick={runner.scanResults?.textures ? () => setActiveModal('textures') : undefined}
        />
        <ChecklistRow
          status={internalStatus}
          loading={scanningId === 'internal'}
          title={t('scanner:optimizer.optimize.internal.title')}
          detail={
            internalStatus === 'error'
              ? (runner.scanResults?.errors.internal ?? 'Scan failed')
              : internalStatus === 'ok'
                ? 'No duplicate internal assets found'
                : 'Link identical files inside mods to save disk space without deleting anything'
          }
          badge={
            internalStatus === 'warn' && internalSummary
              ? `${internalSummary.eligibleGroups.length} groups · ${formatBytes(internalSummary.totalWastedBytes)}`
              : undefined
          }
          actionLabel={internalStatus === 'warn' ? 'Review' : 'Scan'}
          onAction={() => {
            if (internalStatus === 'warn') setActiveModal('internal');
            else void scanTool('internal');
          }}
          onRowClick={internalSummary ? () => setActiveModal('internal') : undefined}
        />
        <ChecklistRow
          status={previewsStatus}
          loading={scanningId === 'previews'}
          title={t('scanner:optimizer.optimize.previews.title')}
          detail={
            previewsStatus === 'error'
              ? (runner.scanResults?.errors.previews ?? 'Scan failed')
              : previewsStatus === 'ok'
                ? 'All mod preview images are already compact'
                : 'Compress oversized preview images inside mod folders'
          }
          badge={
            previewsStatus === 'warn'
              ? `${previewCount} files · ${formatBytes(previewBytes)}`
              : undefined
          }
          actionLabel={previewsStatus === 'warn' ? 'Review' : 'Scan'}
          onAction={() => {
            if (previewsStatus === 'warn') setActiveModal('previews');
            else void scanTool('previews');
          }}
          onRowClick={runner.scanResults?.previews ? () => setActiveModal('previews') : undefined}
        />
        <ChecklistRow
          status={iniRefsStatus}
          loading={scanningId === 'ini_refs'}
          title={t('scanner:optimizer.optimize.ini_refs.title')}
          detail={
            iniRefsStatus === 'error'
              ? (iniRefsError ?? 'Scan failed')
              : iniRefsStatus === 'ok'
                ? t('scanner:optimizer.optimize.ini_refs.empty')
                : t('scanner:optimizer.optimize.ini_refs.desc')
          }
          badge={
            iniRefsStatus === 'warn' && iniRefs
              ? `${iniRefs.length} refs · ${formatBytes(iniRefsTotalBytes)}`
              : undefined
          }
          actionLabel={iniRefsStatus === 'warn' ? 'Review' : 'Scan'}
          onAction={() => {
            if (iniRefsStatus === 'warn') setActiveModal('ini_refs');
            else void scanTool('ini_refs');
          }}
          onRowClick={iniRefs ? () => setActiveModal('ini_refs') : undefined}
        />
      </ChecklistGroup>

      {/* Detail Modals */}
      <OptimizerToolModal
        open={activeModal === 'textures'}
        title={t('scanner:optimizer.optimize.textures.title')}
        description={t('scanner:optimizer.optimize.textures.desc')}
        headerAction={
          <button
            type="button"
            className="btn btn-outline btn-xs gap-1.5"
            disabled={busy || scanningId === 'textures'}
            onClick={() => void scanTool('textures')}
          >
            <RefreshCw
              size={13}
              className={scanningId === 'textures' ? 'animate-spin' : undefined}
              aria-hidden="true"
            />
            {t('settings:diagnostics.actions.rescan', 'Rescan')}
          </button>
        }
        footer={
          <>
            <button
              type="button"
              className="btn btn-ghost btn-xs gap-1 text-base-content/70"
              disabled={busy}
              onClick={() => void runner.handleRestoreTextureBackups()}
            >
              <RotateCcw size={12} aria-hidden="true" />
              {t('scanner:optimizer.optimize.textures.restore_backups')}
            </button>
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
                disabled={busy || actionableTextureCount === 0}
                onClick={() => {
                  setActiveModal(null);
                  void runner.executeSingleTask('textures');
                }}
              >
                <Sparkles size={14} aria-hidden="true" />
                {t('scanner:optimizer.optimize.textures.resize_count', {
                  count: actionableTextureCount,
                  defaultValue: 'Resize {{count}} textures',
                })}
              </button>
            </div>
          </>
        }
        onClose={() => setActiveModal(null)}
      >
        <div className="space-y-4 text-xs">
          {runner.scanResults?.textures && (
            <p className="text-base-content/80 tabular-nums">
              {t('scanner:optimizer.optimize.textures.plan_summary', {
                actionable: actionableTextureCount,
                size: formatBytes(actionableTextureBytes),
                skipped: skippedTextureCount,
              })}
            </p>
          )}
          <div className="flex flex-wrap items-center gap-3">
            <label className="flex items-center gap-2">
              <span className="text-base-content/65">
                {t('scanner:optimizer.optimize.textures.max_dim')}
              </span>
              <select
                className="select select-bordered select-xs"
                value={runner.textureMaxDim}
                disabled={busy}
                onChange={(event) => runner.setTextureMaxDim(Number(event.target.value))}
              >
                {TEXTURE_DIM_OPTIONS.map((size) => (
                  <option key={size} value={size}>
                    {t('scanner:optimizer.optimize.dim_px', { size })}
                  </option>
                ))}
              </select>
            </label>
          </div>
          <div className="grid grid-cols-1 gap-2 rounded-lg border border-base-content/10 bg-base-200/30 p-3 sm:grid-cols-2">
            <label className="flex cursor-pointer items-center gap-2">
              <input
                type="checkbox"
                className="checkbox checkbox-xs"
                checked={runner.createTextureBackup}
                disabled={busy}
                onChange={(event) => runner.setCreateTextureBackup(event.target.checked)}
              />
              {t('scanner:optimizer.optimize.textures.create_backup')}
            </label>
            <label className="flex cursor-pointer items-center gap-2">
              <input
                type="checkbox"
                className="checkbox checkbox-xs"
                checked={runner.generateMips}
                disabled={busy}
                onChange={(event) => runner.setGenerateMips(event.target.checked)}
              />
              {t('scanner:optimizer.optimize.textures.generate_mips')}
            </label>
            <label className="flex cursor-pointer items-center gap-2">
              <input
                type="checkbox"
                className="checkbox checkbox-xs"
                checked={runner.skipLinearMaps}
                disabled={busy}
                onChange={(event) => runner.setSkipLinearMaps(event.target.checked)}
              />
              {t('scanner:optimizer.optimize.textures.skip_linear_maps')}
            </label>
            <label className="flex cursor-pointer items-center gap-2">
              <input
                type="checkbox"
                className="checkbox checkbox-xs"
                checked={runner.encodeBc7Diffuse}
                disabled={busy}
                onChange={(event) => runner.setEncodeBc7Diffuse(event.target.checked)}
              />
              {t('scanner:optimizer.optimize.textures.encode_bc7_diffuse')}
            </label>
          </div>
          <p className="text-[11px] text-base-content/60">
            {t('scanner:optimizer.optimize.textures.rgba_note')}
          </p>
        </div>
      </OptimizerToolModal>

      <OptimizerToolModal
        open={activeModal === 'internal'}
        title={t('scanner:optimizer.optimize.internal.title')}
        description={t('scanner:optimizer.optimize.internal.desc')}
        size="wide"
        headerAction={
          <button
            type="button"
            className="btn btn-outline btn-xs gap-1.5"
            disabled={busy || scanningId === 'internal'}
            onClick={() => void scanTool('internal')}
          >
            <RefreshCw
              size={13}
              className={scanningId === 'internal' ? 'animate-spin' : undefined}
              aria-hidden="true"
            />
            {t('settings:diagnostics.actions.rescan', 'Rescan')}
          </button>
        }
        footer={
          <>
            <span className="text-xs text-base-content/60 tabular-nums">
              {internalSummary
                ? `${internalSummary.eligibleGroups.length} groups · ${formatBytes(internalSummary.totalWastedBytes)}`
                : ''}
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
                className="btn btn-primary btn-sm"
                disabled={busy || !internalSummary || internalSummary.eligibleGroups.length === 0}
                onClick={() => {
                  setActiveModal(null);
                  void runner.executeSingleTask('internal');
                }}
              >
                {t('scanner:optimizer.optimize.internal.link_files', 'Link identical files')}
              </button>
            </div>
          </>
        }
        onClose={() => setActiveModal(null)}
      >
        {!internalSummary || internalSummary.visibleGroups.length === 0 ? (
          <p className="py-6 text-center text-xs text-base-content/60">
            {t(
              'scanner:optimizer.optimize.internal.empty_short',
              'No duplicate internal files found',
            )}
          </p>
        ) : (
          <div className="max-h-96 divide-y divide-base-content/10 overflow-y-auto rounded-lg border border-base-content/10 bg-base-200/20 text-xs">
            {internalSummary.visibleGroups.map((group) => (
              <div key={group.groupId} className="space-y-1 px-3 py-2.5">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <span className="font-medium text-base-content">{group.modDisplayName}</span>
                  <span className="badge badge-xs badge-success badge-soft tabular-nums">
                    {t('scanner:internal_assets.save_badge', {
                      size: formatBytes(group.wastedBytes),
                      defaultValue: 'Save {{size}}',
                    })}
                  </span>
                </div>
                <p className="break-all font-mono text-[11px] text-success">{group.keeperPath}</p>
                {group.duplicatePaths.map((dupPath) => (
                  <p
                    key={dupPath}
                    className="break-all pl-2 font-mono text-[11px] text-base-content/65"
                  >
                    {dupPath}
                  </p>
                ))}
              </div>
            ))}
          </div>
        )}
      </OptimizerToolModal>

      <OptimizerToolModal
        open={activeModal === 'previews'}
        title={t('scanner:optimizer.optimize.previews.title')}
        description={t('scanner:optimizer.optimize.previews.desc')}
        headerAction={
          <button
            type="button"
            className="btn btn-outline btn-xs gap-1.5"
            disabled={busy || scanningId === 'previews'}
            onClick={() => void scanTool('previews')}
          >
            <RefreshCw
              size={13}
              className={scanningId === 'previews' ? 'animate-spin' : undefined}
              aria-hidden="true"
            />
            {t('settings:diagnostics.actions.rescan', 'Rescan')}
          </button>
        }
        footer={
          <>
            <span className="text-[11px] text-base-content/60">
              {t('scanner:optimizer.optimize.previews.auto_backup_note')}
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
                className="btn btn-primary btn-sm"
                disabled={busy || previewCount === 0}
                onClick={() => {
                  setActiveModal(null);
                  void runner.executeSingleTask('previews');
                }}
              >
                {t('scanner:optimizer.optimize.previews.compress_count', {
                  count: previewCount,
                  defaultValue: 'Compress {{count}} previews',
                })}
              </button>
            </div>
          </>
        }
        onClose={() => setActiveModal(null)}
      >
        <div className="space-y-4 text-xs">
          {runner.scanResults?.previews && (
            <p className="text-base-content/80 tabular-nums">
              {t('scanner:optimizer.optimize.previews.plan_summary', {
                total: previewCount,
                size: formatBytes(previewBytes),
                skipped: runner.scanResults.previews.skipped_optimized,
              })}
            </p>
          )}
          <div className="flex flex-wrap items-center gap-3">
            <label className="flex items-center gap-2">
              <span className="text-base-content/65">
                {t('scanner:optimizer.optimize.previews.max_dim')}
              </span>
              <select
                className="select select-bordered select-xs"
                value={runner.previewMaxDim}
                disabled={busy}
                onChange={(event) => runner.setPreviewMaxDim(Number(event.target.value))}
              >
                {PREVIEW_DIM_OPTIONS.map((dim) => (
                  <option key={dim} value={dim}>
                    {t('scanner:optimizer.optimize.dim_px', { size: dim })}
                  </option>
                ))}
              </select>
            </label>
            <select
              className="select select-bordered select-xs"
              value={runner.deletePreviewOriginals ? 'replace' : 'keep'}
              disabled={busy}
              onChange={(event) =>
                runner.setDeletePreviewOriginals(event.target.value === 'replace')
              }
            >
              <option value="keep">{t('scanner:optimizer.optimize.previews.mode_keep')}</option>
              <option value="replace">
                {t('scanner:optimizer.optimize.previews.mode_replace')}
              </option>
            </select>
            <label className="flex cursor-pointer items-center gap-2">
              <input
                type="checkbox"
                className="checkbox checkbox-xs"
                checked={runner.reoptimizePreviews}
                disabled={busy}
                onChange={(event) => runner.setReoptimizePreviews(event.target.checked)}
              />
              {t('scanner:optimizer.optimize.previews.reoptimize')}
            </label>
          </div>
        </div>
      </OptimizerToolModal>

      <OptimizerToolModal
        open={activeModal === 'ini_refs'}
        title={t('scanner:optimizer.optimize.ini_refs.title')}
        description={t('scanner:optimizer.optimize.ini_refs.desc')}
        size="wide"
        headerAction={
          <button
            type="button"
            className="btn btn-outline btn-xs gap-1.5"
            disabled={busy || scanningId === 'ini_refs'}
            onClick={() => void scanTool('ini_refs')}
          >
            <RefreshCw
              size={13}
              className={scanningId === 'ini_refs' ? 'animate-spin' : undefined}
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
        {!iniRefs || iniRefs.length === 0 ? (
          <p className="py-6 text-center text-xs text-base-content/60">
            {t('scanner:optimizer.optimize.ini_refs.empty')}
          </p>
        ) : (
          <div className="max-h-96 divide-y divide-base-content/10 overflow-y-auto rounded-lg border border-base-content/10 bg-base-200/20 text-xs">
            {iniRefs.slice(0, 40).map((group) => (
              <div key={group.blake3} className="space-y-1 px-3 py-2.5">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <span className="break-all font-mono text-[11px] text-success">
                    {group.canonicalRelPath}
                  </span>
                  <span className="text-[11px] tabular-nums text-base-content/65">
                    {t('scanner:optimizer.optimize.ini_refs.refs_with_size', {
                      count: group.references.length,
                      size: formatBytes(group.reclaimableBytes),
                      defaultValue: '{{count}} refs · {{size}}',
                    })}
                  </span>
                </div>
                {group.duplicateRelPaths.map((dup) => (
                  <p
                    key={dup}
                    className="break-all pl-2 font-mono text-[11px] text-base-content/65"
                  >
                    {dup}
                  </p>
                ))}
              </div>
            ))}
          </div>
        )}
      </OptimizerToolModal>
    </div>
  );
}
