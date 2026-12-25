import { useEffect, useState } from 'react';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { open as openDialog } from '@tauri-apps/plugin-dialog';
import { Copy, FolderOpen, PackageCheck, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { commands } from '@/shared/api/tauri/bindings';
import type {
  ModpackExportFormat,
  ModpackExportPreview,
  ModpackExportResult,
} from '@/shared/api/tauri/bindings.gen';
import { formatAppError } from '@/shared/lib/appError';
import { isDemoMode } from '@/shared/lib/appMode';
import { formatBytes } from '@/shared/lib/utils/formatters';
import { toast } from '@/shared/ui/toast';

interface ExportPackModalProps {
  open: boolean;
  gameId: string;
  modPaths: string[];
  defaultPackName?: string;
  onClose: () => void;
}

interface ExportProgressPayload {
  done: number;
  total: number;
  current: string;
}

export function ExportPackModal({
  open,
  gameId,
  modPaths,
  defaultPackName = 'emmm-modpack',
  onClose,
}: ExportPackModalProps) {
  const { t } = useTranslation(['collections', 'common']);
  const [packName, setPackName] = useState(defaultPackName);
  const [destinationDir, setDestinationDir] = useState('');
  const [format, setFormat] = useState<ModpackExportFormat>('zip');
  const [organizeByObject, setOrganizeByObject] = useState(true);
  const [stripInternalFiles, setStripInternalFiles] = useState(true);
  const [forceEnabledNames, setForceEnabledNames] = useState(false);
  const [includeUnsafe, setIncludeUnsafe] = useState(false);

  const [preview, setPreview] = useState<ModpackExportPreview | null>(null);
  const [previewError, setPreviewError] = useState<string | null>(null);
  const [isExporting, setIsExporting] = useState(false);
  const [progress, setProgress] = useState<ExportProgressPayload | null>(null);
  const [result, setResult] = useState<ModpackExportResult | null>(null);

  const modPathsKey = modPaths.join('\n');
  useEffect(() => {
    if (!open) return;
    setPackName(defaultPackName);
    setDestinationDir('');
    setFormat('zip');
    setOrganizeByObject(true);
    setStripInternalFiles(true);
    setForceEnabledNames(false);
    setIncludeUnsafe(false);
    setPreview(null);
    setPreviewError(null);
    setProgress(null);
    setResult(null);
    setIsExporting(false);
  }, [defaultPackName, gameId, modPathsKey, open]);

  useEffect(() => {
    if (!open || isDemoMode) return;
    let disposed = false;
    let unlisten: UnlistenFn | undefined;
    void listen<ExportProgressPayload>('export:progress', ({ payload }) => {
      if (!disposed && payload) {
        setProgress(payload);
      }
    }).then((stop) => {
      if (disposed) stop();
      else unlisten = stop;
    });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [open]);

  if (!open) return null;

  const buildRequest = (dest: string) => ({
    game_id: gameId,
    mod_paths: modPaths,
    destination_dir: dest,
    pack_name: packName.trim() || 'emmm-modpack',
    format,
    organize_by_object: organizeByObject,
    strip_internal_files: stripInternalFiles,
    force_enabled_names: forceEnabledNames,
    include_unsafe: includeUnsafe,
  });

  const handleChooseDestination = async () => {
    try {
      const selected = await openDialog({ directory: true, multiple: false });
      if (typeof selected !== 'string') return;
      setDestinationDir(selected);
      setPreviewError(null);
      setResult(null);
      const nextPreview = await commands.previewModpackExport(buildRequest(selected));
      setPreview(nextPreview);
    } catch (error) {
      setPreview(null);
      setPreviewError(formatAppError(error));
    }
  };

  const handleRunPreview = async () => {
    if (!destinationDir.trim()) return;
    setPreviewError(null);
    try {
      setPreview(await commands.previewModpackExport(buildRequest(destinationDir)));
    } catch (error) {
      setPreview(null);
      setPreviewError(formatAppError(error));
    }
  };

  const handleExport = async () => {
    if (!destinationDir.trim() || isExporting) return;
    setIsExporting(true);
    setPreviewError(null);
    setProgress({ done: 0, total: modPaths.length, current: '' });
    try {
      const completed = await commands.executeModpackExport(buildRequest(destinationDir));
      setResult(completed);
      toast.success(
        t('collections:export_modal.exported_toast', { count: completed.exported_count }),
      );
    } catch (error) {
      setPreviewError(formatAppError(error));
    } finally {
      setIsExporting(false);
    }
  };

  const handleCancel = () => {
    if (isExporting) {
      void commands.cancelModpackExport().catch(() => undefined);
      return;
    }
    onClose();
  };

  const handleOpenOutput = () => {
    const target = result?.output_path || destinationDir;
    if (!target) return;
    void commands.revealExportOutput(target).catch((error) => {
      toast.error(formatAppError(error));
    });
  };

  const handleCopyShareCode = () => {
    if (!result?.share_code) return;
    void navigator.clipboard
      .writeText(result.share_code)
      .then(() => toast.success(t('collections:export_modal.share_code_copied')))
      .catch(() => toast.error(t('collections:export_modal.share_code_failed')));
  };

  return (
    <dialog open className="modal modal-open bg-overlay-mask backdrop-blur-sm" aria-modal="true">
      <section className="modal-box max-w-lg border border-base-content/10 bg-base-100">
        <div className="mb-4 flex items-center justify-between">
          <h3 className="flex items-center gap-2 text-base font-semibold">
            <PackageCheck size={18} className="text-primary" aria-hidden="true" />
            <span>{t('collections:export_modal.title', { count: modPaths.length })}</span>
          </h3>
          <button
            type="button"
            className="btn btn-ghost btn-xs btn-square"
            aria-label={t('common:actions.close', 'Close')}
            onClick={handleCancel}
          >
            <X size={16} aria-hidden="true" />
          </button>
        </div>

        <div className="space-y-3 text-xs">
          <div className="space-y-2.5 rounded-xl border border-base-content/10 bg-base-200/30 p-3">
            <div className="grid grid-cols-1 gap-2 sm:grid-cols-3">
              <label className="form-control sm:col-span-2">
                <span className="label-text mb-1 text-xs font-medium">
                  {t('collections:export_modal.pack_name')}
                </span>
                <input
                  type="text"
                  className="input input-bordered input-xs"
                  value={packName}
                  disabled={isExporting}
                  onChange={(event) => {
                    setPackName(event.target.value);
                    setPreview(null);
                    setPreviewError(null);
                  }}
                />
              </label>
              <label className="form-control">
                <span className="label-text mb-1 text-xs font-medium">
                  {t('collections:export_modal.format')}
                </span>
                <select
                  className="select select-bordered select-xs"
                  value={format}
                  disabled={isExporting}
                  onChange={(event) => {
                    setFormat(event.target.value as ModpackExportFormat);
                    setPreview(null);
                    setPreviewError(null);
                  }}
                >
                  <option value="zip">{t('collections:export_modal.format_zip')}</option>
                  <option value="folder">{t('collections:export_modal.format_folder')}</option>
                </select>
              </label>
            </div>

            <div className="flex items-end gap-2">
              <label className="form-control flex-1">
                <span className="label-text mb-1 text-xs font-medium">
                  {t('collections:export_modal.destination')}
                </span>
                <input
                  type="text"
                  className="input input-bordered input-xs"
                  placeholder={t('collections:export_modal.destination_placeholder')}
                  value={destinationDir}
                  disabled={isExporting}
                  onChange={(event) => {
                    setDestinationDir(event.target.value);
                    setPreview(null);
                    setPreviewError(null);
                  }}
                />
              </label>
              <button
                type="button"
                className="btn btn-outline btn-xs"
                disabled={isExporting}
                onClick={() => void handleChooseDestination()}
              >
                {t('collections:export_modal.browse')}
              </button>
            </div>
          </div>

          <div className="grid grid-cols-1 gap-2 rounded-xl border border-base-content/10 bg-base-200/30 p-3 sm:grid-cols-2">
            <label className="flex cursor-pointer items-center gap-2">
              <input
                type="checkbox"
                className="checkbox checkbox-xs"
                checked={organizeByObject}
                disabled={isExporting}
                onChange={(event) => {
                  setOrganizeByObject(event.target.checked);
                  setPreview(null);
                  setPreviewError(null);
                }}
              />
              <span>{t('collections:export_modal.organize_by_object')}</span>
            </label>
            <label className="flex cursor-pointer items-center gap-2">
              <input
                type="checkbox"
                className="checkbox checkbox-xs"
                checked={stripInternalFiles}
                disabled={isExporting}
                onChange={(event) => {
                  setStripInternalFiles(event.target.checked);
                  setPreview(null);
                  setPreviewError(null);
                }}
              />
              <span>{t('collections:export_modal.strip_internal')}</span>
            </label>
            <label className="flex cursor-pointer items-center gap-2">
              <input
                type="checkbox"
                className="checkbox checkbox-xs"
                checked={forceEnabledNames}
                disabled={isExporting}
                onChange={(event) => {
                  setForceEnabledNames(event.target.checked);
                  setPreview(null);
                  setPreviewError(null);
                }}
              />
              <span>{t('collections:export_modal.force_enabled_names')}</span>
            </label>
            <label className="flex cursor-pointer items-center gap-2">
              <input
                type="checkbox"
                className="checkbox checkbox-xs"
                checked={includeUnsafe}
                disabled={isExporting}
                onChange={(event) => {
                  setIncludeUnsafe(event.target.checked);
                  setPreview(null);
                  setPreviewError(null);
                }}
              />
              <span>{t('collections:export_modal.include_unsafe')}</span>
            </label>
          </div>

          {previewError && (
            <div className="alert alert-error py-2 text-xs" role="alert">
              <span>{previewError}</span>
            </div>
          )}

          {preview && !result && (
            <div className="rounded-lg border border-base-content/10 bg-base-200/50 p-2.5 space-y-1">
              <p className="font-medium">
                {t('collections:export_modal.ready_summary', {
                  count: preview.mod_count,
                  size: formatBytes(preview.total_bytes),
                })}
              </p>
              {(preview.skipped_missing > 0 || preview.skipped_unsafe > 0) && (
                <p className="text-base-content/65">
                  {t('collections:export_modal.skipped_summary', {
                    missing: preview.skipped_missing,
                    unsafe: preview.skipped_unsafe,
                  })}
                </p>
              )}
              <p className="truncate text-[11px] text-base-content/60">
                {preview.destination_path}
              </p>
            </div>
          )}

          {isExporting && progress && (
            <div className="space-y-1">
              <progress
                className="progress progress-primary w-full"
                value={progress.done}
                max={Math.max(1, progress.total)}
              />
              <p className="truncate text-[11px] text-base-content/65">
                {progress.done}/{progress.total} · {progress.current}
              </p>
            </div>
          )}

          {result && (
            <div className="rounded-lg border border-success/30 bg-success/10 p-3 space-y-2">
              <p className="font-semibold text-success">
                {t('collections:export_modal.exported_summary', {
                  count: result.exported_count,
                  size: formatBytes(result.total_bytes),
                })}
              </p>
              <p className="truncate text-[11px] text-base-content/70">{result.output_path}</p>
              <div className="flex flex-wrap gap-2">
                <button
                  type="button"
                  className="btn btn-outline btn-xs gap-1"
                  onClick={handleOpenOutput}
                >
                  <FolderOpen size={12} aria-hidden="true" />
                  <span>{t('collections:export_modal.open_output')}</span>
                </button>
                {result.share_code && (
                  <button
                    type="button"
                    className="btn btn-outline btn-xs gap-1"
                    onClick={handleCopyShareCode}
                  >
                    <Copy size={12} aria-hidden="true" />
                    <span>{t('collections:export_modal.copy_share_code')}</span>
                  </button>
                )}
              </div>
            </div>
          )}
        </div>

        <div className="modal-action">
          {!result && destinationDir.trim() && (
            <button
              type="button"
              className="btn btn-ghost btn-xs"
              disabled={isExporting}
              onClick={() => void handleRunPreview()}
            >
              {t('collections:export_modal.preview')}
            </button>
          )}
          <button type="button" className="btn btn-ghost btn-xs" onClick={handleCancel}>
            {isExporting
              ? t('collections:export_modal.cancel_export')
              : t('common:actions.close', 'Close')}
          </button>
          {!result && (
            <button
              type="button"
              className="btn btn-primary btn-xs"
              disabled={isExporting || !destinationDir.trim()}
              onClick={() => void handleExport()}
            >
              {isExporting
                ? t('collections:export_modal.exporting')
                : t('collections:export_modal.export')}
            </button>
          )}
        </div>
      </section>
      <form method="dialog" className="modal-backdrop" aria-hidden="true">
        <button type="button" onClick={handleCancel}>
          {t('common:actions.close', 'Close')}
        </button>
      </form>
    </dialog>
  );
}
