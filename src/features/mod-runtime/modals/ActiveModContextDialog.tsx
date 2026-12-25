import { useEffect, useState } from 'react';
import { ShieldAlert, Loader2 } from 'lucide-react';
import { useTranslation } from 'react-i18next';

interface ActiveModContextDialogProps {
  open: boolean;
  modName: string;
  targetSafeStatus: boolean;
  isProcessing: boolean;
  onConfirm: () => void;
  onCancel: () => void;
}

export default function ActiveModContextDialog({
  open,
  modName,
  targetSafeStatus,
  isProcessing,
  onConfirm,
  onCancel,
}: ActiveModContextDialogProps) {
  const { t } = useTranslation(['folder_grid', 'common']);
  const [isChecked, setIsChecked] = useState(false);

  useEffect(() => {
    if (!open) {
      setIsChecked(false);
    }
  }, [open, modName, targetSafeStatus]);

  if (!open) return null;

  return (
    <dialog
      className={`modal modal-middle z-[100] ${open ? 'modal-open' : ''} bg-overlay-mask`}
      aria-labelledby="active-mod-context-dialog-title"
    >
      <div className="modal-box relative flex max-h-[calc(100dvh-1.5rem)] w-[calc(100%-1.5rem)] max-w-md flex-col overflow-hidden border border-base-content/10 bg-base-100 shadow-none">
        {isProcessing && (
          <div className="absolute inset-0 z-50 flex flex-col items-center justify-center bg-base-100/95">
            <Loader2
              size={20}
              className="mb-3 animate-spin text-base-content/70 motion-reduce:animate-none"
            />
            <p className="font-medium">{t('context.switching')}</p>
          </div>
        )}

        <div className="min-h-0 flex-1 overflow-y-auto pr-1">
          <h3 className="mb-4 flex items-center gap-2 text-base font-medium text-base-content">
            <ShieldAlert size={18} className="text-warning" />
            <span id="active-mod-context-dialog-title">{t('context_dialog.title')}</span>
          </h3>

          <div className="mb-4 rounded-md bg-base-200 p-4">
            <p className="text-sm mb-2">
              {t('context_dialog.move_message', {
                modName,
                target: targetSafeStatus
                  ? t('context_dialog.target_safe')
                  : t('context_dialog.target_unsafe'),
              })}
            </p>
            <p className="text-sm text-base-content/70">{t('context_dialog.active_warning')}</p>
          </div>

          <label className="label cursor-pointer justify-start gap-3 rounded-md border border-base-content/10 px-3 py-2.5 transition-colors hover:bg-base-200">
            <input
              type="checkbox"
              className="checkbox checkbox-primary"
              checked={isChecked}
              onChange={(e) => setIsChecked(e.target.checked)}
              disabled={isProcessing}
            />
            <span className="label-text font-medium text-sm">
              {t('context_dialog.confirm_checkbox')}
            </span>
          </label>
        </div>

        <div className="modal-action mt-4 shrink-0 gap-2">
          <button className="btn btn-ghost" onClick={onCancel} disabled={isProcessing}>
            {t('common:actions.cancel')}
          </button>
          <button
            className="btn btn-warning"
            disabled={!isChecked || isProcessing}
            onClick={onConfirm}
          >
            {t('context_dialog.confirm_action')}
          </button>
        </div>
      </div>
      <form method="dialog" className="modal-backdrop">
        <button onClick={onCancel} disabled={isProcessing}>
          {t('common:actions.close')}
        </button>
      </form>
    </dialog>
  );
}
