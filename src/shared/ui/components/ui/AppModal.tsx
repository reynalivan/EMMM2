import { X } from 'lucide-react';
import { type ReactNode, useEffect } from 'react';
import { createPortal } from 'react-dom';
import { useTranslation } from 'react-i18next';

export type AppModalSize = 'xs' | 'sm' | 'md' | 'default' | 'wide';

const SIZE_CLASSES: Record<AppModalSize, string> = {
  xs: 'max-w-sm',
  sm: 'max-w-lg',
  md: 'max-w-2xl',
  default: 'max-w-3xl',
  wide: 'max-w-5xl',
};

export interface AppModalProps {
  open: boolean;
  title: ReactNode;
  description?: string;
  headerAction?: ReactNode;
  footer?: ReactNode;
  size?: AppModalSize;
  ariaLabel?: string;
  bodyClassName?: string;
  backdropClassName?: string;
  footerClassName?: string;
  boxClassName?: string;
  portalTarget?: 'workspace' | 'body';
  disableClose?: boolean;
  onClose: () => void;
  children: ReactNode;
}

export function AppModal({
  open,
  title,
  description,
  headerAction,
  footer,
  size = 'default',
  ariaLabel,
  bodyClassName,
  backdropClassName,
  footerClassName,
  boxClassName,
  portalTarget = 'workspace',
  disableClose = false,
  onClose,
  children,
}: AppModalProps) {
  const { t } = useTranslation(['common']);

  const safeClose = () => {
    if (!disableClose) onClose();
  };

  useEffect(() => {
    if (!open || disableClose) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault();
        onClose();
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [disableClose, onClose, open]);

  if (!open || typeof document === 'undefined') {
    return null;
  }

  const root =
    portalTarget === 'body'
      ? document.body
      : (document.getElementById('workspace-main') ?? document.body);
  const closeLabel = t('common:actions.close', 'Close');

  return createPortal(
    <dialog
      open
      aria-label={ariaLabel}
      className="modal modal-open modal-bottom p-0 sm:modal-middle sm:p-4"
      onCancel={(event) => {
        event.preventDefault();
        safeClose();
      }}
      onClose={safeClose}
    >
      <div
        className={`modal-box flex max-h-[90dvh] w-full ${SIZE_CLASSES[size]} flex-col overflow-hidden rounded-t-2xl border border-base-content/10 bg-base-100 p-0 shadow-none sm:max-h-[calc(100dvh-2.5rem)] sm:rounded-xl ${boxClassName ?? ''}`}
      >
        <div className="flex flex-col gap-2.5 border-b border-base-content/10 px-4 py-3.5 sm:flex-row sm:items-start sm:justify-between sm:gap-3 sm:px-5 sm:py-4">
          <div className="flex items-start justify-between gap-2 sm:min-w-0 sm:flex-1">
            <div className="min-w-0 flex-1">
              <h2 className="text-base font-semibold text-base-content">{title}</h2>
              {description && <p className="mt-0.5 text-xs text-base-content/65">{description}</p>}
            </div>
            <button
              type="button"
              className="btn btn-ghost btn-sm btn-square min-h-9 min-w-9 shrink-0 sm:hidden"
              aria-label={closeLabel}
              disabled={disableClose}
              onClick={safeClose}
            >
              <X size={16} aria-hidden="true" />
            </button>
          </div>
          <div className="flex shrink-0 items-center justify-end gap-2">
            {headerAction}
            <button
              type="button"
              className="btn btn-ghost btn-sm btn-square hidden sm:inline-flex"
              aria-label={closeLabel}
              disabled={disableClose}
              onClick={safeClose}
            >
              <X size={16} aria-hidden="true" />
            </button>
          </div>
        </div>
        <div
          className={
            bodyClassName ??
            `min-h-0 flex-1 overflow-y-auto px-4 py-4 sm:px-5 ${
              footer ? '' : 'pb-[max(1rem,env(safe-area-inset-bottom))]'
            }`
          }
        >
          {children}
        </div>
        {footer && (
          <div
            className={
              footerClassName ??
              'flex flex-wrap items-center justify-between gap-2 border-t border-base-content/10 bg-base-200/30 px-4 py-3 pb-[max(0.75rem,env(safe-area-inset-bottom))] sm:px-5'
            }
          >
            {footer}
          </div>
        )}
      </div>
      <form method="dialog" className={`modal-backdrop ${backdropClassName ?? ''}`}>
        <button type="button" disabled={disableClose} onClick={safeClose}>
          {closeLabel}
        </button>
      </form>
    </dialog>,
    root,
  );
}
