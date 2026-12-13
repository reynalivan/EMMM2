/**
 * Reusable confirmation dialog using DaisyUI modal + HTML <dialog>.
 * Covers: NC-3.3-02 (Delete non-empty folder prompt)
 */

import { useDialogSync } from '@/shared/lib/hooks/useDialogSync';
import { useRef } from 'react';
import { AlertTriangle } from 'lucide-react';
import { useTranslation } from 'react-i18next';

export interface ConfirmDialogProps {
  open: boolean;
  title: string;
  message: string;
  confirmLabel?: string;
  cancelLabel?: string;
  danger?: boolean;
  onConfirm: () => void;
  onCancel: () => void;
}

export default function ConfirmDialog({
  open,
  title,
  message,
  confirmLabel,
  cancelLabel,
  danger = false,
  onConfirm,
  onCancel,
}: ConfirmDialogProps) {
  const { t } = useTranslation(['common']);
  const dialogRef = useRef<HTMLDialogElement>(null);

  useDialogSync(dialogRef, open);

  return (
    <dialog
      ref={dialogRef}
      className="modal modal-bottom sm:modal-middle"
      onCancel={(event) => {
        event.preventDefault();
        onCancel();
      }}
    >
      <div className="modal-box max-w-sm border border-base-content/10 bg-base-100 shadow-none">
        {/* Icon + Title */}
        <div className="flex items-start gap-3">
          <div
            className={`shrink-0 rounded-md p-1.5 ${
              danger ? 'bg-error/10 text-error' : 'bg-warning/10 text-warning'
            }`}
          >
            <AlertTriangle size={18} />
          </div>
          <div className="flex-1 min-w-0">
            <h3 className="text-base font-medium text-base-content">{title}</h3>
            <p className="mt-1 text-sm leading-relaxed text-base-content/70">{message}</p>
          </div>
        </div>

        {/* Actions */}
        <div className="modal-action mt-5 gap-2">
          <button type="button" className="btn btn-sm btn-ghost" onClick={onCancel}>
            {cancelLabel || t('actions.cancel')}
          </button>
          <button
            type="button"
            className={`btn btn-sm ${danger ? 'btn-error' : 'btn-primary'}`}
            onClick={onConfirm}
          >
            {confirmLabel || t('actions.confirm')}
          </button>
        </div>
      </div>

      {/* Backdrop closes on click */}
      <div className="modal-backdrop">
        <button type="button" onClick={onCancel}>
          {t('actions.close')}
        </button>
      </div>
    </dialog>
  );
}
