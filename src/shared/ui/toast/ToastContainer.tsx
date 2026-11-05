import { X, CheckCircle, AlertCircle, Info, AlertTriangle } from 'lucide-react';
import { useCallback, useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { createPortal } from 'react-dom';
import { useToastStore, type Toast } from './store';

const icons = {
  success: <CheckCircle size={18} />,
  error: <AlertCircle size={18} />,
  info: <Info size={18} />,
  warning: <AlertTriangle size={18} />,
};

const colors = {
  success: 'alert-success text-success-content',
  error: 'alert-error text-error-content',
  info: 'alert-info text-info-content',
  warning: 'alert-warning text-warning-content',
};

export function ToastContainer() {
  const { toasts, removeToast } = useToastStore();
  const { t: translate } = useTranslation(['common']);
  const layerRef = useRef<HTMLDivElement>(null);
  const hasToasts = toasts.length > 0;

  useEffect(() => {
    const layer = layerRef.current;
    if (!layer) return;
    if (typeof layer.showPopover !== 'function') {
      layer.removeAttribute('popover');
      return;
    }
    const isOpen = layer.matches(':popover-open');
    if (hasToasts && !isOpen) layer.showPopover();
    if (!hasToasts && isOpen) layer.hidePopover();
  }, [hasToasts]);

  return createPortal(
    <div
      ref={layerRef}
      popover="manual"
      className="workspace-toast-layer toast toast-end toast-bottom flex flex-col gap-2 p-4"
    >
      {toasts.map((toast) => (
        <ToastItem
          key={toast.id}
          toast={toast}
          onDismiss={removeToast}
          dismissLabel={translate('actions.dismiss')}
        />
      ))}
    </div>,
    document.body,
  );
}

function ToastItem({
  toast,
  onDismiss,
  dismissLabel,
}: {
  toast: Toast;
  onDismiss: (id: string) => void;
  dismissLabel: string;
}) {
  const [isExiting, setIsExiting] = useState(false);
  const dismiss = useCallback(() => onDismiss(toast.id), [onDismiss, toast.id]);
  const beginDismiss = useCallback(() => setIsExiting(true), []);

  useEffect(() => {
    if (isExiting) {
      const timer = setTimeout(dismiss, 160);
      return () => clearTimeout(timer);
    }
  }, [dismiss, isExiting]);

  useEffect(() => {
    if (!isExiting && toast.duration && toast.duration > 0 && toast.duration !== Infinity) {
      const timer = setTimeout(beginDismiss, toast.duration);
      return () => clearTimeout(timer);
    }
  }, [beginDismiss, isExiting, toast.duration]);

  return (
    <div
      className={`alert ${colors[toast.type]} min-w-75 border border-base-content/10 shadow-sm ${
        isExiting ? 'workspace-toast-exit' : 'workspace-toast-enter'
      } flex justify-between`}
      role={toast.type === 'error' ? 'alert' : 'status'}
    >
      <div className="flex items-center gap-2">
        {icons[toast.type]}
        <span className="text-sm font-medium">{toast.message}</span>
      </div>
      <div className="flex items-center gap-1">
        {toast.action && (
          <button
            onClick={() => {
              toast.action!.onClick();
              beginDismiss();
            }}
            className="btn btn-ghost btn-xs font-medium opacity-90 hover:opacity-100"
          >
            {toast.action.label}
          </button>
        )}
        <button
          onClick={beginDismiss}
          aria-label={dismissLabel}
          className="btn btn-ghost btn-xs btn-circle opacity-80 hover:opacity-100"
        >
          <X size={14} />
        </button>
      </div>
    </div>
  );
}
