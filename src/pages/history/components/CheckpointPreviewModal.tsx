import { useEffect, useState } from 'react';
import { AlertTriangle, ChevronDown, History } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import {
  commands,
  type CheckpointRestoreOptions,
  type CheckpointRestorePreview,
} from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { PreviewModalShell } from './PreviewModalShell';

export interface CheckpointPreviewModalProps {
  checkpointId: string | null;
  onClose: () => void;
  onConfirm: (checkpointId: string, options: CheckpointRestoreOptions) => Promise<void>;
}

export function CheckpointPreviewModal({
  checkpointId,
  onClose,
  onConfirm,
}: CheckpointPreviewModalProps) {
  const { t } = useTranslation('history');
  const [preview, setPreview] = useState<CheckpointRestorePreview | null>(null);
  const [loading, setLoading] = useState(false);
  const [executing, setExecuting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [options, setOptions] = useState<CheckpointRestoreOptions>({
    restore_mod_states: true,
    restore_object_metadata: true,
    restore_collections: false,
  });

  useEffect(() => {
    if (!checkpointId) {
      setPreview(null);
      setError(null);
      return;
    }
    let cancelled = false;
    setLoading(true);
    setError(null);
    commands
      .previewCheckpointRestore(checkpointId)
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
  }, [checkpointId]);

  if (!checkpointId) return null;

  const handleConfirm = async () => {
    setExecuting(true);
    try {
      await onConfirm(checkpointId, options);
      onClose();
    } finally {
      setExecuting(false);
    }
  };

  const hasAnyDiff = Boolean(
    preview &&
    (preview.mods_to_enable > 0 ||
      preview.mods_to_disable > 0 ||
      preview.objects_to_revert > 0 ||
      preview.collections_to_restore > 0),
  );

  return (
    <PreviewModalShell
      titleId="checkpoint-preview-title"
      title={t('preview.checkpoint_title')}
      icon={<History size={16} className="text-primary" aria-hidden="true" />}
      maxWidthClass="max-w-md"
      loading={loading}
      error={error}
      confirmLabel={t('actions.confirm_restore')}
      confirmDisabled={loading || executing || !preview}
      executing={executing}
      onClose={onClose}
      onConfirm={() => void handleConfirm()}
    >
      {preview && (
        <>
          <p className="rounded-lg bg-base-200/60 px-3 py-2.5 font-medium text-base-content">
            {preview.label}
          </p>

          {!hasAnyDiff ? (
            <p className="text-xs text-base-content/65">{t('preview.no_changes')}</p>
          ) : (
            <div className="flex flex-wrap gap-1.5 text-xs">
              {preview.mods_to_enable > 0 && (
                <span className="badge badge-success badge-outline">
                  {t('preview.mods_to_enable', { count: preview.mods_to_enable })}
                </span>
              )}
              {preview.mods_to_disable > 0 && (
                <span className="badge badge-warning badge-outline">
                  {t('preview.mods_to_disable', { count: preview.mods_to_disable })}
                </span>
              )}
              {preview.objects_to_revert > 0 && (
                <span className="badge badge-info badge-outline">
                  {t('preview.objects_to_revert', { count: preview.objects_to_revert })}
                </span>
              )}
              {preview.collections_to_restore > 0 && (
                <span className="badge badge-neutral badge-outline">
                  {t('preview.collections_to_restore', { count: preview.collections_to_restore })}
                </span>
              )}
              {preview.missing_mods.length > 0 && (
                <span className="badge badge-error badge-outline">
                  {t('preview.missing_mods', { count: preview.missing_mods.length })}
                </span>
              )}
              {preview.cold_storage_skipped.length > 0 && (
                <span className="badge badge-ghost badge-outline">
                  {t('preview.cold_skipped', { count: preview.cold_storage_skipped.length })}
                </span>
              )}
              {preview.locked_collections_skipped.length > 0 && (
                <span className="badge badge-warning badge-outline">
                  {t('preview.locked_skipped', {
                    count: preview.locked_collections_skipped.length,
                  })}
                </span>
              )}
              {preview.safe_mode_excluded > 0 && (
                <span className="badge badge-warning badge-outline">
                  {t('preview.safe_excluded', { count: preview.safe_mode_excluded })}
                </span>
              )}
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

          <details className="group rounded-lg border border-base-content/10 bg-base-200/40 px-3 py-2 text-xs">
            <summary className="flex cursor-pointer list-none items-center justify-between font-medium text-base-content/75">
              <span>{t('actions.more_options')}</span>
              <ChevronDown size={14} className="transition-transform group-open:rotate-180" />
            </summary>
            <div className="mt-2.5 space-y-2 border-t border-base-content/10 pt-2.5">
              {(
                [
                  ['restore_mod_states', 'checkpoints.restore_mod_states'],
                  ['restore_object_metadata', 'checkpoints.restore_object_metadata'],
                  ['restore_collections', 'checkpoints.restore_collections'],
                ] as const
              ).map(([field, labelKey]) => (
                <label key={field} className="flex cursor-pointer items-center gap-2">
                  <input
                    type="checkbox"
                    className="checkbox checkbox-xs checkbox-primary"
                    checked={Boolean(options[field])}
                    onChange={(e) => setOptions((prev) => ({ ...prev, [field]: e.target.checked }))}
                  />
                  <span>{t(labelKey)}</span>
                </label>
              ))}
            </div>
          </details>
        </>
      )}
    </PreviewModalShell>
  );
}
