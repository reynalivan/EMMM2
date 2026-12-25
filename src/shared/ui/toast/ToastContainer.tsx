import { X, CheckCircle, AlertCircle, Info, AlertTriangle } from 'lucide-react';
import { useCallback, useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { createPortal } from 'react-dom';
import { useAppStore } from '@/app/store';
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
  const workspaceView = useAppStore((state) => state.workspaceView);
  const { t: translate } = useTranslation(['common']);
  const layerRef = useRef<HTMLDivElement>(null);
  const hasToasts = toasts.length > 0;
  const isBrowserView = workspaceView === 'browser';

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
      data-browser-overlay={isBrowserView && hasToasts ? 'true' : undefined}
      className={`workspace-toast-layer toast flex flex-col gap-2 ${
        isBrowserView ? 'toast-top toast-center pt-1.5' : 'toast-end toast-bottom p-4'
      }`}
    >
      {toasts.map((toast) => (
        <ToastItem
          key={toast.id}
          toast={toast}
          onDismiss={removeToast}
          dismissLabel={translate('actions.dismiss')}
          repeatedLabel={
            (toast.count ?? 1) > 1
              ? translate('actions.repeated_count', { count: toast.count })
              : undefined
          }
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
  repeatedLabel,
}: {
  toast: Toast;
  onDismiss: (id: string) => void;
  dismissLabel: string;
  repeatedLabel?: string;
}) {
  const [isExiting, setIsExiting] = useState(false);
  const [isPaused, setIsPaused] = useState(false);
  const remainingRef = useRef<number>(toast.duration ?? 0);
  const startedAtRef = useRef<number | null>(null);
  const dismiss = useCallback(() => onDismiss(toast.id), [onDismiss, toast.id]);
  const beginDismiss = useCallback(() => setIsExiting(true), []);

  useEffect(() => {
    remainingRef.current = toast.duration ?? 0;
  }, [toast.duration, toast.updatedAt]);

  useEffect(() => {
    if (isExiting) {
      const timer = setTimeout(dismiss, 160);
      return () => clearTimeout(timer);
    }
  }, [dismiss, isExiting]);

  useEffect(() => {
    if (
      isExiting ||
      isPaused ||
      !toast.duration ||
      toast.duration <= 0 ||
      toast.duration === Infinity
    ) {
      return;
    }
    const waitMs = Math.max(0, remainingRef.current);
    startedAtRef.current = Date.now();
    const timer = setTimeout(beginDismiss, waitMs);
    return () => {
      clearTimeout(timer);
      if (startedAtRef.current !== null) {
        remainingRef.current = Math.max(
          0,
          remainingRef.current - (Date.now() - startedAtRef.current),
        );
        startedAtRef.current = null;
      }
    };
  }, [beginDismiss, isExiting, isPaused, toast.duration, toast.updatedAt]);

  return (
    <div
      className={`alert ${colors[toast.type]} min-w-75 max-w-md border border-base-content/10 shadow-sm ${
        isExiting ? 'workspace-toast-exit' : 'workspace-toast-enter'
      } flex justify-between`}
      role={toast.type === 'error' ? 'alert' : 'status'}
      onMouseEnter={() => setIsPaused(true)}
      onMouseLeave={() => setIsPaused(false)}
      onFocusCapture={() => setIsPaused(true)}
      onBlurCapture={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget as Node | null)) {
          setIsPaused(false);
        }
      }}
    >
      <div className="flex min-w-0 items-center gap-2">
        <span className="shrink-0">{icons[toast.type]}</span>
        <span className="min-w-0 break-words text-sm font-medium">{toast.message}</span>
        {(toast.count ?? 1) > 1 && (
          <span
            className="badge badge-xs shrink-0 border-current/20 bg-base-100/20 font-mono tabular-nums text-current"
            aria-label={repeatedLabel}
          >
            ×{toast.count}
          </span>
        )}
      </div>
      <div className="flex shrink-0 items-center gap-1">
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
