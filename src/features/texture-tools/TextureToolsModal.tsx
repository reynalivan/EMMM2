import { useCallback, useEffect, useRef, useState } from 'react';
import { AlertTriangle, ArrowRight, RotateCcw, ShieldCheck, Sliders, Trash2 } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { commands } from '@/shared/api/tauri/bindings';
import type { TextureBackupSummary, TextureBatchPlan } from '@/shared/api/tauri/bindings.gen';
import { formatAppError } from '@/shared/lib/appError';
import { runWithBusy } from '@/shared/lib/runAction';
import { formatBytes } from '@/shared/lib/utils/formatters';
import { AppModal } from '@/shared/ui/components/ui/AppModal';
import ConfirmDialog from '@/shared/ui/components/ui/ConfirmDialog';
import { toast } from '@/shared/ui/toast';

interface TextureToolsModalProps {
  open: boolean;
  gameId: string;
  targetPath: string;
  initialMaxDim?: number;
  autoScan?: boolean;
  onChanged?: () => void;
  onClose: () => void;
}

export function TextureToolsModal({
  open,
  gameId,
  targetPath,
  initialMaxDim,
  autoScan = false,
  onChanged,
  onClose,
}: TextureToolsModalProps) {
  const { t } = useTranslation('common');
  const [maxDim, setMaxDim] = useState(initialMaxDim ?? 2048);
  const [createBackup, setCreateBackup] = useState(true);
  const [generateMips, setGenerateMips] = useState(true);
  const [skipLinearMaps, setSkipLinearMaps] = useState(true);
  const [encodeBc7Diffuse, setEncodeBc7Diffuse] = useState(true);
  const [allowLarger, setAllowLarger] = useState(false);
  const [plan, setPlan] = useState<TextureBatchPlan | null>(null);
  const [backupSummary, setBackupSummary] = useState<TextureBackupSummary | null>(null);
  const [confirmMode, setConfirmMode] = useState<'apply' | 'restore' | 'delete' | null>(null);
  const [busy, setBusy] = useState(false);
  const [jobId, setJobId] = useState<string | null>(null);
  const contextVersionRef = useRef(0);
  const backupRequestIdRef = useRef(0);
  const scanRequestIdRef = useRef(0);

  const refreshBackups = useCallback(async () => {
    const requestId = ++backupRequestIdRef.current;
    try {
      const summary = await commands.textureToolsInspectBackups(gameId, targetPath);
      if (backupRequestIdRef.current !== requestId) return;
      setBackupSummary(summary);
    } catch {
      if (backupRequestIdRef.current !== requestId) return;
      setBackupSummary(null);
    }
  }, [gameId, targetPath]);

  const runScan = useCallback(
    async (dimension: number) => {
      const requestId = ++scanRequestIdRef.current;
      setBusy(true);
      try {
        const nextPlan = await commands.textureToolsPreviewBatch(gameId, targetPath, dimension);
        if (scanRequestIdRef.current !== requestId) return;
        setPlan(nextPlan);
      } catch (err) {
        if (scanRequestIdRef.current !== requestId) return;
        toast.error(formatAppError(err));
      } finally {
        if (scanRequestIdRef.current === requestId) {
          setBusy(false);
        }
      }
    },
    [gameId, targetPath],
  );

  useEffect(() => {
    setPlan(null);
    setConfirmMode(null);
    setBackupSummary(null);
    setBusy(false);
    return () => {
      contextVersionRef.current += 1;
      backupRequestIdRef.current += 1;
      scanRequestIdRef.current += 1;
    };
  }, [open, gameId, targetPath]);

  useEffect(() => {
    if (!open) return;
    const startDim = initialMaxDim ?? 2048;
    if (initialMaxDim) {
      setMaxDim(startDim);
    }
    void refreshBackups();
    if (autoScan) {
      void runScan(startDim);
    }
  }, [open, initialMaxDim, autoScan, refreshBackups, runScan]);

  if (!open) return null;

  const isEligible = (entry: TextureBatchPlan['entries'][number]) =>
    !entry.skip_reason &&
    entry.target_width !== null &&
    entry.target_height !== null &&
    !(skipLinearMaps && entry.linear_warning);
  const eligibleCount = plan ? plan.entries.filter(isEligible).length : 0;
  const skippedCount = plan ? plan.entries.length - eligibleCount : 0;
  const hasEntryVram = Boolean(
    plan && plan.entries.some((entry) => entry.est_before_vram_bytes !== undefined),
  );
  const beforeVram =
    plan && hasEntryVram
      ? plan.entries.reduce((sum, entry) => sum + (entry.est_before_vram_bytes ?? 0), 0)
      : (plan?.est_before_vram_bytes ?? 0);
  const afterVram =
    plan && hasEntryVram
      ? plan.entries.reduce(
          (sum, entry) =>
            sum +
            (isEligible(entry)
              ? (entry.est_after_vram_bytes ?? entry.est_before_vram_bytes ?? 0)
              : (entry.est_before_vram_bytes ?? 0)),
          0,
        )
      : (plan?.est_after_vram_bytes ?? 0);
  const savedVram = Math.max(0, beforeVram - afterVram);
  const savedPct = beforeVram > 0 ? Math.round((savedVram / beforeVram) * 100) : 0;
  const beforeFile = plan ? plan.entries.reduce((sum, entry) => sum + entry.file_size_bytes, 0) : 0;
  const afterFile =
    plan && hasEntryVram
      ? plan.entries.reduce(
          (sum, entry) =>
            sum +
            (isEligible(entry)
              ? (entry.est_after_file_bytes ?? entry.file_size_bytes)
              : entry.file_size_bytes),
          0,
        )
      : (plan?.est_after_file_bytes ?? 0);
  const hasBackups = (backupSummary?.file_count ?? 0) > 0;

  const handleScan = async () => {
    await runScan(maxDim);
  };

  const handleApply = () => {
    if (!plan) return;
    setConfirmMode(null);
    const actionVersion = contextVersionRef.current;
    const id = `tex-${crypto.randomUUID()}`;
    setJobId(id);
    return runWithBusy(
      setBusy,
      async () => {
        try {
          const result = await commands.textureToolsExecuteBatch(
            gameId,
            id,
            targetPath,
            plan.entries,
            {
              create_backup: createBackup,
              allow_larger_output: allowLarger,
              generate_mipmaps: generateMips,
              skip_linear_maps: skipLinearMaps,
              encode_bc7_diffuse: encodeBc7Diffuse,
            },
          );
          const summaryMsg = t(
            result.cancelled ? 'texture_tools.result_cancelled' : 'texture_tools.result_summary',
            {
              completed: result.completed,
              skipped: result.skipped,
              failed: result.failed,
            },
          );
          if (result.failed > 0) toast.warning(summaryMsg);
          else toast.success(summaryMsg);
          if (contextVersionRef.current === actionVersion) {
            setPlan(null);
            await refreshBackups();
          }
          onChanged?.();
        } finally {
          if (contextVersionRef.current === actionVersion) {
            setJobId(null);
          }
        }
      },
      (msg) => toast.error(msg),
    );
  };

  const handleCancel = async () => {
    if (!jobId) return;
    try {
      await commands.textureToolsCancelBatch(jobId);
    } catch (err) {
      toast.error(formatAppError(err));
    }
  };

  const handleRestore = () => {
    setConfirmMode(null);
    const actionVersion = contextVersionRef.current;
    return runWithBusy(
      setBusy,
      async () => {
        const count = await commands.textureToolsRestoreBackups(gameId, targetPath);
        toast.success(t('texture_tools.restored_summary', { count }));
        if (contextVersionRef.current === actionVersion) {
          setPlan(null);
          await refreshBackups();
        }
        onChanged?.();
      },
      (msg) => toast.error(msg),
    );
  };

  const handleDeleteBackups = () => {
    setConfirmMode(null);
    const actionVersion = contextVersionRef.current;
    return runWithBusy(
      setBusy,
      async () => {
        const deleted = await commands.textureToolsDeleteBackups(gameId, targetPath);
        toast.success(
          t('texture_tools.deleted_backups_summary', {
            count: deleted.file_count,
            size: formatBytes(deleted.total_bytes, 1),
          }),
        );
        if (contextVersionRef.current === actionVersion) {
          await refreshBackups();
        }
        onChanged?.();
      },
      (msg) => toast.error(msg),
    );
  };

  return (
    <AppModal
      open={open}
      size="md"
      portalTarget="body"
      disableClose={busy || Boolean(confirmMode)}
      ariaLabel={t('texture_tools.title')}
      title={
        <span className="flex items-center gap-2 text-sm font-semibold">
          <Sliders size={16} className="text-primary" aria-hidden="true" />
          {t('texture_tools.title')}
        </span>
      }
      onClose={onClose}
    >
      <div className="flex flex-col gap-3 text-xs">
        <div className="space-y-2">
          <div className="grid grid-cols-3 gap-2">
            {[
              {
                dim: 1024,
                label: t('texture_tools.preset_fast_title', { defaultValue: 'Lighter (FPS)' }),
                desc: t('texture_tools.preset_fast_desc', { defaultValue: 'Smallest · 1024 px' }),
              },
              {
                dim: 2048,
                label: t('texture_tools.preset_balanced_title', { defaultValue: 'Balanced' }),
                desc: t('texture_tools.preset_balanced_desc', {
                  defaultValue: 'Recommended · 2048 px',
                }),
              },
              {
                dim: 4096,
                label: t('texture_tools.preset_sharp_title', { defaultValue: 'High detail' }),
                desc: t('texture_tools.preset_sharp_desc', { defaultValue: 'Sharpest · 4096 px' }),
              },
            ].map((preset) => {
              const active = maxDim === preset.dim;
              return (
                <button
                  key={preset.dim}
                  type="button"
                  disabled={busy}
                  onClick={() => {
                    const hadPlan = plan !== null;
                    setMaxDim(preset.dim);
                    setPlan(null);
                    if (hadPlan) void runScan(preset.dim);
                  }}
                  className={`flex flex-col items-start gap-0.5 rounded-lg border px-2.5 py-2 text-left transition-colors ${
                    active
                      ? 'border-primary bg-primary/10 text-base-content'
                      : 'border-base-content/10 bg-base-200/35 text-base-content/75 hover:border-base-content/25'
                  }`}
                >
                  <span className="text-xs font-semibold leading-tight">{preset.label}</span>
                  <span className="text-[10px] leading-tight text-base-content/55">
                    {preset.desc}
                  </span>
                </button>
              );
            })}
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <button
              type="button"
              className="btn btn-primary btn-xs"
              disabled={busy}
              onClick={() => void handleScan()}
            >
              {t('texture_tools.scan')}
            </button>
            <button
              type="button"
              className="btn btn-ghost btn-xs gap-1"
              disabled={busy || !hasBackups}
              onClick={() => setConfirmMode('restore')}
              title={
                hasBackups && backupSummary
                  ? t('texture_tools.backup_found', {
                      count: backupSummary.file_count,
                      size: formatBytes(backupSummary.total_bytes, 1),
                    })
                  : t('texture_tools.backup_none')
              }
            >
              <RotateCcw size={12} aria-hidden="true" />
              {t('texture_tools.restore_bak')}
              {hasBackups && backupSummary ? ` (${backupSummary.file_count})` : ''}
            </button>
            <span
              className={`badge badge-xs ml-auto ${
                createBackup ? 'badge-success badge-soft' : 'badge-warning badge-soft'
              }`}
            >
              {t(createBackup ? 'texture_tools.backup_on' : 'texture_tools.backup_off')}
            </span>
          </div>
        </div>

        <details className="rounded-lg border border-base-content/10 bg-base-200/30 px-2.5 py-2">
          <summary className="cursor-pointer select-none font-medium text-base-content/75">
            {t('texture_tools.advanced_options')}
          </summary>
          <div className="mt-2 flex flex-wrap gap-3">
            <label className="flex cursor-pointer items-center gap-1.5">
              <input
                type="checkbox"
                className="checkbox checkbox-xs"
                checked={createBackup}
                onChange={(e) => setCreateBackup(e.target.checked)}
              />
              {t('texture_tools.create_backup')}
            </label>
            <label className="flex cursor-pointer items-center gap-1.5">
              <input
                type="checkbox"
                className="checkbox checkbox-xs"
                checked={generateMips}
                onChange={(e) => setGenerateMips(e.target.checked)}
              />
              {t('texture_tools.generate_mips')}
            </label>
            <label className="flex cursor-pointer items-center gap-1.5">
              <input
                type="checkbox"
                className="checkbox checkbox-xs"
                checked={skipLinearMaps}
                onChange={(e) => setSkipLinearMaps(e.target.checked)}
              />
              {t('texture_tools.skip_linear')}
            </label>
            <label className="flex cursor-pointer items-center gap-1.5">
              <input
                type="checkbox"
                className="checkbox checkbox-xs"
                checked={encodeBc7Diffuse}
                onChange={(e) => setEncodeBc7Diffuse(e.target.checked)}
              />
              {t('texture_tools.encode_bc7')}
            </label>
            <label className="flex cursor-pointer items-center gap-1.5">
              <input
                type="checkbox"
                className="checkbox checkbox-xs"
                checked={allowLarger}
                onChange={(e) => setAllowLarger(e.target.checked)}
              />
              {t('texture_tools.allow_larger')}
            </label>
          </div>
        </details>

        {hasBackups && backupSummary && (
          <div className="flex flex-wrap items-center justify-between gap-2 text-[11px] text-base-content/70">
            <div className="flex items-center gap-1.5">
              <ShieldCheck size={12} className="text-success" aria-hidden="true" />
              <span>
                {t('texture_tools.backup_found', {
                  count: backupSummary.file_count,
                  size: formatBytes(backupSummary.total_bytes, 1),
                })}
              </span>
            </div>
            <button
              type="button"
              className="btn btn-ghost btn-xs h-6 min-h-6 gap-1 px-1.5 text-[11px] text-error hover:bg-error/10"
              disabled={busy}
              onClick={() => setConfirmMode('delete')}
            >
              <Trash2 size={11} aria-hidden="true" />
              {t('texture_tools.delete_bak')}
            </button>
          </div>
        )}

        {plan && (
          <>
            <div
              className="grid gap-2 rounded-lg border border-base-content/10 bg-base-200/40 p-2.5 sm:grid-cols-2"
              data-testid="texture-before-after"
            >
              <div className="space-y-0.5">
                <div className="text-[11px] text-base-content/65">
                  {t('texture_tools.est_vram_label')}
                </div>
                <div className="flex flex-wrap items-center gap-1.5 font-mono text-xs font-semibold">
                  <span>{formatBytes(beforeVram, 1)}</span>
                  <ArrowRight size={12} className="text-base-content/45" aria-hidden="true" />
                  <span className={savedVram > 0 ? 'text-success' : ''}>
                    {formatBytes(afterVram, 1)}
                  </span>
                  {savedVram > 0 && (
                    <span className="badge badge-success badge-xs font-sans">
                      {`-${formatBytes(savedVram, 1)} (${savedPct}%)`}
                    </span>
                  )}
                </div>
              </div>
              <div className="space-y-0.5">
                <div className="text-[11px] text-base-content/65">
                  {t('texture_tools.est_disk_label')}
                </div>
                <div className="flex flex-wrap items-center gap-1.5 font-mono text-xs font-semibold">
                  <span>{formatBytes(beforeFile, 1)}</span>
                  <ArrowRight size={12} className="text-base-content/45" aria-hidden="true" />
                  <span className={afterFile < beforeFile ? 'text-success' : ''}>
                    {formatBytes(afterFile, 1)}
                  </span>
                </div>
              </div>
            </div>

            <div className="flex flex-wrap gap-1.5">
              <span className="badge badge-outline badge-xs">
                {t('texture_tools.summary_found', { count: plan.total_found })}
              </span>
              <span className="badge badge-success badge-outline badge-xs">
                {t('texture_tools.summary_actionable', { count: eligibleCount })}
              </span>
              <span className="badge badge-ghost badge-xs">
                {t('texture_tools.summary_skipped', { count: skippedCount })}
              </span>
            </div>

            {plan.entries.length === 0 ? (
              <p className="rounded-lg border border-base-content/10 py-6 text-center opacity-60">
                {t('texture_tools.empty_scan')}
              </p>
            ) : (
              <div className="max-h-60 overflow-y-auto rounded-lg border border-base-content/10">
                <table className="table table-xs">
                  <thead>
                    <tr>
                      <th>{t('texture_tools.col_file')}</th>
                      <th>{t('texture_tools.col_size')}</th>
                      <th>{t('texture_tools.col_status')}</th>
                    </tr>
                  </thead>
                  <tbody>
                    {plan.entries.map((entry) => (
                      <tr key={entry.path}>
                        <td className="max-w-[240px] truncate" title={entry.rel_path}>
                          {entry.rel_path}
                        </td>
                        <td className="font-mono">
                          {entry.current_width}x{entry.current_height}
                          {entry.target_width && entry.target_height
                            ? ` → ${entry.target_width}x${entry.target_height}`
                            : ''}
                        </td>
                        <td>
                          {entry.skip_reason ? (
                            <span className="opacity-60">{entry.skip_reason}</span>
                          ) : entry.linear_warning && skipLinearMaps ? (
                            <span className="opacity-60">
                              {t('texture_tools.protected_linear')}
                            </span>
                          ) : entry.linear_warning ? (
                            <span className="inline-flex items-center gap-1 text-warning">
                              <AlertTriangle size={11} aria-hidden="true" />
                              {t('texture_tools.linear_warning')}
                            </span>
                          ) : (
                            <span className="text-success">{t('texture_tools.ready')}</span>
                          )}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </>
        )}

        <div className="flex justify-end gap-2 pt-1">
          {jobId && (
            <button
              type="button"
              className="btn btn-error btn-xs"
              onClick={() => void handleCancel()}
            >
              {t('texture_tools.cancel')}
            </button>
          )}
          <button
            type="button"
            className="btn btn-primary btn-xs"
            disabled={busy || !plan || eligibleCount === 0}
            onClick={() => setConfirmMode('apply')}
          >
            {t('texture_tools.apply')} ({eligibleCount})
          </button>
        </div>
      </div>

      <ConfirmDialog
        open={confirmMode === 'apply'}
        title={t('texture_tools.confirm_apply_title')}
        message={
          createBackup
            ? t('texture_tools.confirm_apply_msg', {
                count: eligibleCount,
                before: formatBytes(beforeVram, 1),
                after: formatBytes(afterVram, 1),
                saved: formatBytes(savedVram, 1),
              })
            : t('texture_tools.confirm_apply_no_backup_msg', {
                count: eligibleCount,
                before: formatBytes(beforeVram, 1),
                after: formatBytes(afterVram, 1),
              })
        }
        confirmLabel={t('texture_tools.confirm_apply_btn')}
        danger={!createBackup}
        onConfirm={() => void handleApply()}
        onCancel={() => setConfirmMode(null)}
      />

      <ConfirmDialog
        open={confirmMode === 'restore'}
        title={t('texture_tools.confirm_restore_title')}
        message={t('texture_tools.confirm_restore_msg', {
          count: backupSummary?.file_count ?? 0,
          size: formatBytes(backupSummary?.total_bytes ?? 0, 1),
        })}
        confirmLabel={t('texture_tools.confirm_restore_btn')}
        onConfirm={() => void handleRestore()}
        onCancel={() => setConfirmMode(null)}
      />

      <ConfirmDialog
        open={confirmMode === 'delete'}
        title={t('texture_tools.confirm_delete_bak_title')}
        message={t('texture_tools.confirm_delete_bak_msg', {
          count: backupSummary?.file_count ?? 0,
          size: formatBytes(backupSummary?.total_bytes ?? 0, 1),
        })}
        confirmLabel={t('texture_tools.confirm_delete_bak_btn')}
        danger
        onConfirm={() => void handleDeleteBackups()}
        onCancel={() => setConfirmMode(null)}
      />
    </AppModal>
  );
}
