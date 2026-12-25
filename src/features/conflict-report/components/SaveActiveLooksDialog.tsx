import { useQueryClient } from '@tanstack/react-query';
import { ArrowRight, BookmarkCheck, LoaderCircle, Save } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { BulkSaveStateReportDto } from '@/shared/api/tauri/bindings';
import { commands } from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { useDialogSync } from '@/shared/lib/hooks/useDialogSync';
import { publishQueryInvalidations, publishQueryScopes } from '@/shared/lib/queryRefresh';
import { toast } from '@/shared/ui/toast';

interface SaveActiveLooksDialogProps {
  open: boolean;
  gameId: string | null;
  collectionId?: string | null;
  collectionName?: string | null;
  onClose: () => void;
}

export function SaveActiveLooksDialog({
  open,
  gameId,
  collectionId = null,
  collectionName = null,
  onClose,
}: SaveActiveLooksDialogProps) {
  const { t } = useTranslation(['preview', 'common']);
  const queryClient = useQueryClient();
  const dialogRef = useRef<HTMLDialogElement>(null);
  const onCloseRef = useRef(onClose);
  useEffect(() => {
    onCloseRef.current = onClose;
  }, [onClose]);
  const [report, setReport] = useState<BulkSaveStateReportDto | null>(null);
  const [isLoading, setIsLoading] = useState(false);
  const [isSaving, setIsSaving] = useState(false);

  useDialogSync(dialogRef, open);

  useEffect(() => {
    if (!open || !gameId) {
      setReport(null);
      return;
    }
    let cancelled = false;
    setIsLoading(true);
    commands
      .scanActiveModsSaveDiffCmd(gameId, collectionId ?? null)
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
  }, [open, gameId, collectionId]);

  const handleRequestClose = () => {
    if (!isSaving) onCloseRef.current();
  };

  const handleSaveAll = async () => {
    if (!gameId || isSaving) return;
    setIsSaving(true);
    try {
      const updated = await commands.saveAllActiveModsPreferencesCmd(gameId, collectionId ?? null);
      setReport(updated);
      void publishQueryInvalidations(queryClient, [['modPreferences']], 'active');
      void publishQueryScopes(queryClient, ['previewDetails'], 'active');
      toast.success(
        t('preview:preferences.save_looks_done', {
          mods: updated.affected_mods,
          vars: updated.updated_vars,
        }),
      );
      onClose();
    } catch (error) {
      toast.error(formatAppError(error));
    } finally {
      setIsSaving(false);
    }
  };

  return (
    <dialog
      ref={dialogRef}
      className="modal"
      aria-labelledby="save-active-looks-dialog-title"
      onCancel={(e) => {
        e.preventDefault();
        handleRequestClose();
      }}
      onClose={handleRequestClose}
    >
      <div className="modal-box max-w-lg border border-base-content/10 bg-base-200/95">
        <div className="flex items-center gap-2">
          <Save size={18} className="text-primary" aria-hidden="true" />
          <h3 id="save-active-looks-dialog-title" className="text-base font-bold">
            {collectionName
              ? t('preview:preferences.save_looks_title_collection', { name: collectionName })
              : t('preview:preferences.save_looks_title')}
          </h3>
        </div>
        <p className="mt-1 text-xs text-base-content/70">
          {t('preview:preferences.save_looks_desc')}
        </p>

        <div className="mt-4">
          {isLoading ? (
            <div className="flex items-center gap-2 py-4 text-sm text-base-content/75">
              <LoaderCircle size={16} className="animate-spin text-primary" />
              <span>{t('preview:preferences.save_looks_scanning')}</span>
            </div>
          ) : report ? (
            <div className="space-y-3 text-sm">
              {report.changed_vars === 0 ? (
                <div className="space-y-1.5">
                  <p className="text-base-content/80">
                    {t('preview:preferences.save_looks_none', { scanned: report.scanned_mods })}
                  </p>
                  <p className="text-xs text-base-content/60">
                    {t('preview:preferences.save_looks_empty_tip')}
                  </p>
                </div>
              ) : (
                <>
                  <div className="flex items-start gap-2 rounded-lg border border-primary/30 bg-primary/10 p-2.5 text-xs text-base-content">
                    <BookmarkCheck size={16} className="mt-0.5 shrink-0 text-primary" />
                    <span>
                      {t('preview:preferences.save_looks_summary', {
                        mods: report.affected_mods,
                        vars: report.changed_vars,
                      })}
                    </span>
                  </div>
                  {report.diffs.length > 0 && (
                    <div className="max-h-56 space-y-1.5 overflow-y-auto rounded-lg bg-base-300/60 p-2.5 text-xs">
                      {report.diffs.map((diff) => (
                        <div
                          key={`${diff.mod_name}::${diff.ini_rel_path}::${diff.var_name}`}
                          className="flex flex-wrap items-center justify-between gap-2 border-b border-base-content/8 pb-1 last:border-b-0 last:pb-0"
                        >
                          <div className="min-w-0">
                            <div className="truncate font-medium text-base-content/90">
                              {diff.mod_name}
                            </div>
                            <div
                              className="truncate text-[11px] text-base-content/60"
                              title={diff.ini_rel_path ?? undefined}
                            >
                              {diff.var_name}
                            </div>
                          </div>
                          <div className="flex items-center gap-1.5 text-[11px] tabular-nums">
                            <span className="text-base-content/60">{diff.old_value}</span>
                            <ArrowRight size={11} className="text-base-content/45" />
                            <span className="font-semibold text-success">{diff.new_value}</span>
                          </div>
                        </div>
                      ))}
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
            disabled={isSaving}
            onClick={handleRequestClose}
          >
            {t('common:close', 'Close')}
          </button>
          {report && report.changed_vars > 0 && (
            <button
              type="button"
              className="btn btn-primary btn-sm gap-1.5"
              disabled={isSaving}
              onClick={() => void handleSaveAll()}
            >
              {isSaving ? (
                <LoaderCircle size={14} className="animate-spin" />
              ) : (
                <BookmarkCheck size={14} />
              )}
              <span>{t('preview:preferences.save_looks_apply_btn')}</span>
            </button>
          )}
        </div>
      </div>
    </dialog>
  );
}
