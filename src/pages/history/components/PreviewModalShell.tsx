import type { ReactNode } from 'react';
import { LoaderCircle, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';

export interface PreviewModalShellProps {
  titleId: string;
  title: string;
  icon: ReactNode;
  maxWidthClass?: string;
  loading: boolean;
  error: string | null;
  confirmLabel: string;
  confirmDisabled: boolean;
  executing: boolean;
  onClose: () => void;
  onConfirm: () => void;
  children: ReactNode;
}

export function PreviewModalShell({
  titleId,
  title,
  icon,
  maxWidthClass = 'max-w-lg',
  loading,
  error,
  confirmLabel,
  confirmDisabled,
  executing,
  onClose,
  onConfirm,
  children,
}: PreviewModalShellProps) {
  const { t } = useTranslation('history');

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-overlay-mask p-4 backdrop-blur-sm">
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        className={`flex max-h-[85vh] w-full ${maxWidthClass} flex-col rounded-xl border border-base-content/15 bg-base-100 shadow-2xl`}
      >
        <div className="flex items-center justify-between border-b border-base-content/10 px-4 py-3">
          <h3 id={titleId} className="flex items-center gap-2 text-sm font-semibold">
            {icon}
            {title}
          </h3>
          <button
            type="button"
            className="btn btn-ghost btn-xs btn-square"
            onClick={onClose}
            aria-label={t('actions.cancel')}
          >
            <X size={15} />
          </button>
        </div>

        <div className="flex-1 space-y-3 overflow-y-auto p-4 text-sm">
          {loading ? (
            <div className="flex items-center gap-2 text-base-content/70">
              <LoaderCircle size={16} className="animate-spin" />
              <span>{t('preview.loading')}</span>
            </div>
          ) : error ? (
            <div className="alert alert-error text-xs">{error}</div>
          ) : (
            children
          )}
        </div>

        <div className="flex items-center justify-end gap-2 border-t border-base-content/10 px-4 py-3">
          <button type="button" className="btn btn-ghost btn-sm" onClick={onClose}>
            {t('actions.cancel')}
          </button>
          <button
            type="button"
            className="btn btn-primary btn-sm"
            disabled={confirmDisabled}
            onClick={onConfirm}
          >
            {executing && <LoaderCircle size={14} className="animate-spin" />}
            {confirmLabel}
          </button>
        </div>
      </div>
    </div>
  );
}
