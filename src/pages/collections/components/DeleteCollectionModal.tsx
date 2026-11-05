import { AlertTriangle, Loader2 } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useRef } from 'react';
import { useDialogSync } from '@/shared/lib/hooks/useDialogSync';

interface DeleteCollectionModalProps {
  isOpen: boolean;
  collectionName: string;
  isDeleting: boolean;
  onConfirm: () => void;
  onCancel: () => void;
}

export function DeleteCollectionModal({
  isOpen,
  collectionName,
  isDeleting,
  onConfirm,
  onCancel,
}: DeleteCollectionModalProps) {
  const { t } = useTranslation(['collections']);
  const dialogRef = useRef<HTMLDialogElement>(null);
  useDialogSync(dialogRef, isOpen);

  const handleCancel = () => {
    if (!isDeleting) onCancel();
  };

  if (!isOpen) return null;

  return (
    <dialog
      ref={dialogRef}
      className="modal modal-bottom sm:modal-middle bg-overlay-mask z-[100]"
      onCancel={(event) => {
        event.preventDefault();
        handleCancel();
      }}
      onClose={handleCancel}
    >
      <div className="modal-box relative top-0 max-w-sm border border-base-content/10 bg-base-100 shadow-none">
        <h3 className="mb-3 flex items-center gap-2 text-base font-medium text-base-content">
          <AlertTriangle size={18} className="text-error" />
          {t('list.modal.delete_title', 'Delete Collection')}
        </h3>

        <p className="text-sm text-base-content/80">
          {t(
            'list.modal.delete_confirm',
            'Are you sure you want to delete "{{name}}"? This action cannot be undone.',
            { name: collectionName },
          )}
        </p>

        <div className="modal-action">
          <button className="btn btn-ghost btn-sm" onClick={onCancel} disabled={isDeleting}>
            {t('common:actions.cancel', 'Cancel')}
          </button>
          <button className="btn btn-error btn-sm" onClick={onConfirm} disabled={isDeleting}>
            {isDeleting ? <Loader2 size={14} className="animate-spin" /> : null}
            {t('common:actions.delete', 'Delete')}
          </button>
        </div>
      </div>
      <form
        method="dialog"
        className="modal-backdrop bg-transparent"
        onClick={!isDeleting ? onCancel : undefined}
      >
        <button type="button" disabled={isDeleting}>
          {t('common:actions.close', 'Close')}
        </button>
      </form>
    </dialog>
  );
}
