import { useEffect, useState } from 'react';
import { AlertTriangle, CheckCircle2, FolderOpen, Undo2 } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import {
  commands,
  type UndoExecutionOptions,
  type UndoPreviewReport,
} from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { openRecycleBinSafe, shortPathLabel } from '@/features/history';
import { PreviewModalShell } from './PreviewModalShell';

export interface UndoPreviewModalProps {
  historyId: string | null;
  onClose: () => void;
  onConfirm: (historyId: string, options: UndoExecutionOptions) => Promise<void>;
}

export function UndoPreviewModal({ historyId, onClose, onConfirm }: UndoPreviewModalProps) {
  const { t } = useTranslation('history');
  const [preview, setPreview] = useState<UndoPreviewReport | null>(null);
  const [loading, setLoading] = useState(false);
  const [executing, setExecuting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [allowPartial, setAllowPartial] = useState(false);
  const [skipMissingRecycle, setSkipMissingRecycle] = useState(false);

  useEffect(() => {
    if (!historyId) {
      setPreview(null);
      setError(null);
      return;
    }
    let cancelled = false;
    setLoading(true);
    setError(null);
    setAllowPartial(false);
    setSkipMissingRecycle(false);
    commands
      .previewUndoHistoryAction(historyId)
      .then((data) => {
        if (!cancelled) setPreview(data);
      })
      .catch((err) => {
        if (!cancelled) setError(formatAppError(err));
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [historyId]);

  if (!historyId) return null;

  const handleConfirm = async () => {
    setExecuting(true);
    try {
      await onConfirm(historyId, {
        allow_partial: allowPartial,
        skip_missing_recycle_bin: skipMissingRecycle,
      });
      onClose();
    } finally {
      setExecuting(false);
    }
  };

  return (
    <PreviewModalShell
      titleId="undo-preview-title"
      title={t('preview.undo_title')}
      icon={<Undo2 size={16} className="text-primary" aria-hidden="true" />}
      loading={loading}
      error={error}
      confirmLabel={t('actions.confirm_undo')}
      confirmDisabled={loading || executing || !preview?.can_undo}
      executing={executing}
      onClose={onClose}
      onConfirm={() => void handleConfirm()}
    >
      {preview && (
        <>
          <p className="rounded-lg bg-base-200/60 px-3 py-2.5 font-medium text-base-content">
            {preview.summary_text}
          </p>

          {preview.safe_mode_blocked_count > 0 && (
            <div className="badge badge-warning badge-outline text-xs">
              {t('preview.safe_mode_blocked', { count: preview.safe_mode_blocked_count })}
            </div>
          )}

          {preview.warnings.length > 0 && (
            <div className="rounded-lg border border-warning/30 bg-warning/10 p-3 text-xs">
              <p className="mb-1 flex items-center gap-1.5 font-semibold text-warning">
                <AlertTriangle size={14} />
                {t('preview.warnings')}
              </p>
              <ul className="list-inside list-disc space-y-1 text-base-content/85">
                {preview.warnings.map((w, i) => (
                  <li key={i}>{w}</li>
                ))}
              </ul>
            </div>
          )}

          {preview.blockers.length > 0 && (
            <div className="rounded-lg border border-error/30 bg-error/10 p-3 text-xs">
              <p className="mb-1 flex items-center gap-1.5 font-semibold text-error">
                <AlertTriangle size={14} />
                {t('preview.blockers')}
              </p>
              <ul className="list-inside list-disc space-y-1 text-base-content/85">
                {preview.blockers.map((b, i) => (
                  <li key={i}>{b}</li>
                ))}
              </ul>
            </div>
          )}

          {preview.planned_steps.length > 0 && (
            <div>
              <p className="mb-1.5 text-xs font-semibold text-base-content/70">
                {t('preview.steps')}
              </p>
              <ul className="max-h-48 divide-y divide-base-content/10 overflow-y-auto rounded-lg border border-base-content/10 text-xs">
                {preview.planned_steps.map((step) => (
                  <li
                    key={step.step_id}
                    className="flex items-center justify-between gap-2 px-3 py-2"
                  >
                    <span className="truncate text-base-content/90" title={step.label}>
                      {shortPathLabel(step.label)}
                    </span>
                    {step.can_undo ? (
                      <CheckCircle2 size={14} className="shrink-0 text-success" />
                    ) : (
                      <span className="badge badge-error badge-xs shrink-0">
                        {step.recycle_bin_found === false
                          ? t('step_status.missing')
                          : t('step_status.blocked')}
                      </span>
                    )}
                  </li>
                ))}
              </ul>
            </div>
          )}

          {preview.has_recycle_bin_missing && (
            <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-warning/30 bg-warning/10 p-2.5 text-xs">
              <label className="flex cursor-pointer items-center gap-2">
                <input
                  type="checkbox"
                  className="checkbox checkbox-xs"
                  checked={skipMissingRecycle}
                  onChange={(e) => setSkipMissingRecycle(e.target.checked)}
                />
                <span>{t('actions.skip_missing_recycle')}</span>
              </label>
              <button
                type="button"
                className="btn btn-outline btn-xs gap-1"
                onClick={openRecycleBinSafe}
              >
                <FolderOpen size={12} />
                {t('actions.open_recycle_bin')}
              </button>
            </div>
          )}

          {preview.blockers.length > 0 && preview.can_undo && (
            <label className="flex cursor-pointer items-center gap-2 text-xs">
              <input
                type="checkbox"
                className="checkbox checkbox-xs"
                checked={allowPartial}
                onChange={(e) => setAllowPartial(e.target.checked)}
              />
              <span>{t('actions.allow_partial')}</span>
            </label>
          )}
        </>
      )}
    </PreviewModalShell>
  );
}
