import { useQueryClient } from '@tanstack/react-query';
import { BookmarkCheck, LoaderCircle, ShieldAlert } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { BulkPersistReportDto } from '@/shared/api/tauri/bindings';
import { commands } from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { useDialogSync } from '@/shared/lib/hooks/useDialogSync';
import { publishQueryInvalidations, publishQueryScopes } from '@/shared/lib/queryRefresh';
import { toast } from '@/shared/ui/toast';

interface ResettingModsDialogProps {
  open: boolean;
  gameId: string | null;
  onClose: () => void;
}

export function ResettingModsDialog({ open, gameId, onClose }: ResettingModsDialogProps) {
  const { t } = useTranslation(['preview', 'common']);
  const queryClient = useQueryClient();
  const dialogRef = useRef<HTMLDialogElement>(null);
  const onCloseRef = useRef(onClose);
  useEffect(() => {
    onCloseRef.current = onClose;
  }, [onClose]);
  const [report, setReport] = useState<BulkPersistReportDto | null>(null);
  const [isLoading, setIsLoading] = useState(false);
  const [isApplying, setIsApplying] = useState(false);

  useDialogSync(dialogRef, open);

  useEffect(() => {
    if (!open || !gameId) {
      setReport(null);
      return;
    }
    let cancelled = false;
    setIsLoading(true);
    commands
      .scanUnpersistedGameModsCmd(gameId)
      .then((res) => {
        if (!cancelled) setReport(res);
      })
      .catch((error) => {
        if (!cancelled) {
          toast.error(formatAppError(error));
          onCloseRef.current();
        }
      })
      .finally(() => {
        if (!cancelled) setIsLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [open, gameId]);

  const handleRequestClose = () => {
    if (!isApplying) onCloseRef.current();
  };

  const handleApplyAll = async () => {
    if (!gameId || isApplying) return;
    setIsApplying(true);
    try {
      const updated = await commands.enableAllModsPersistCmd(gameId);
      setReport(updated);
      void publishQueryInvalidations(queryClient, [['modPreferences']], 'active');
      void publishQueryScopes(queryClient, ['previewDetails'], 'active');
      toast.success(
        t('preview:preferences.fix_all_done', {
          mods: updated.affected_mods,
          vars: updated.updated_vars,
        }),
      );
      onClose();
    } catch (error) {
      toast.error(formatAppError(error));
    } finally {
      setIsApplying(false);
    }
  };

  return (
    <dialog
      ref={dialogRef}
      className="modal"
      aria-labelledby="resetting-mods-dialog-title"
      onCancel={(e) => {
        e.preventDefault();
        handleRequestClose();
      }}
      onClose={handleRequestClose}
    >
      <div className="modal-box max-w-md border border-base-content/10 bg-base-200/95">
        <div className="flex items-center gap-2">
          <BookmarkCheck size={18} className="text-primary" aria-hidden="true" />
          <h3 id="resetting-mods-dialog-title" className="text-base font-bold">
            {t('preview:preferences.scan_all_btn')}
          </h3>
        </div>

        <div className="mt-4">
          {isLoading ? (
            <div className="flex items-center gap-2 py-4 text-sm text-base-content/75">
              <LoaderCircle size={16} className="animate-spin text-primary" />
              <span>{t('preview:preferences.scanning_all', 'Scanning installed mods…')}</span>
            </div>
          ) : report ? (
            <div className="space-y-3 text-sm">
              {report.affected_mods === 0 ? (
                <p className="text-base-content/80">
                  {t('preview:preferences.scan_all_none', { scanned: report.scanned_mods })}
                </p>
              ) : (
                <>
                  <div className="flex items-start gap-2 rounded-lg border border-warning/35 bg-warning/10 p-2.5 text-xs text-warning-content">
                    <ShieldAlert size={16} className="mt-0.5 shrink-0 text-warning" />
                    <span>
                      {t('preview:preferences.scan_all_summary', {
                        mods: report.affected_mods,
                        vars: report.unpersisted_vars,
                      })}
                    </span>
                  </div>
                  {report.mod_names.length > 0 && (
                    <div className="max-h-36 overflow-y-auto rounded-lg bg-base-300/60 p-2 font-mono text-xs text-base-content/75">
                      {report.mod_names.join('\n')}
                    </div>
                  )}
                </>
              )}
            </div>
          ) : null}
        </div>

        <div className="modal-action">
          <button
            type="button"
            className="btn btn-ghost btn-sm"
            disabled={isApplying}
            onClick={handleRequestClose}
          >
            {t('common:actions.close', 'Close')}
          </button>
          {report && report.affected_mods > 0 && report.updated_vars === 0 && (
            <button
              type="button"
              className="btn btn-primary btn-sm gap-1.5"
              disabled={isApplying || isLoading}
              onClick={() => void handleApplyAll()}
            >
              {isApplying ? (
                <LoaderCircle size={14} className="animate-spin" />
              ) : (
                <BookmarkCheck size={14} />
              )}
              {t('preview:preferences.fix_all_btn')}
            </button>
          )}
        </div>
      </div>
      <div className="modal-backdrop" onClick={handleRequestClose} />
    </dialog>
  );
}
