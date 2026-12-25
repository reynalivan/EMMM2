import { AlertTriangle, CheckCircle2, Layers, Loader2 } from 'lucide-react';
import { useTranslation } from 'react-i18next';

interface DiscoverExclusiveConfirmModalProps {
  open: boolean;
  modName: string;
  objectName: string;
  enabledModNames: string[];
  confirmLabel: string;
  cancelLabel: string;
  busy?: boolean;
  onConfirm: () => void;
  onCancel: () => void;
}

export function DiscoverExclusiveConfirmModal({
  open,
  modName,
  objectName,
  enabledModNames,
  confirmLabel,
  cancelLabel,
  busy = false,
  onConfirm,
  onCancel,
}: DiscoverExclusiveConfirmModalProps) {
  const { t } = useTranslation('discover');
  if (!open) return null;

  return (
    <dialog
      open
      role="alertdialog"
      aria-modal="true"
      aria-labelledby="discover-exclusive-title"
      className="modal modal-open bg-overlay-mask z-10020 backdrop-blur-sm"
      onClick={onCancel}
    >
      <div
        className="modal-box max-w-md border border-base-content/15 bg-base-100 p-5 shadow-lg"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-start gap-3">
          <span className="flex h-9 w-9 shrink-0 items-center justify-center rounded-lg bg-warning/15 text-warning">
            <AlertTriangle className="h-4.5 w-4.5" aria-hidden="true" />
          </span>
          <div className="min-w-0 flex-1">
            <h3 id="discover-exclusive-title" className="text-sm font-semibold text-base-content">
              {t('exclusive.title', 'Enable only this mod?')}
            </h3>
            <p className="mt-1 text-xs leading-relaxed text-base-content/75">
              {t('exclusive.description', {
                mod: modName,
                object: objectName,
                defaultValue: `Installing "${modName}" for ${objectName} will turn off any other active mods listed below.`,
              })}
            </p>
          </div>
        </div>

        <div className="mt-4 rounded-lg border border-base-content/10 bg-base-200/70 p-3">
          <div className="mb-2 flex items-center gap-1.5 text-xs font-semibold text-base-content/75">
            <Layers className="h-3.5 w-3.5 text-primary" aria-hidden="true" />
            <span>
              {t('exclusive.will_disable_label', {
                count: enabledModNames.length,
                defaultValue: `Will be disabled (${enabledModNames.length})`,
              })}
            </span>
          </div>

          {enabledModNames.length === 0 ? (
            <div className="flex items-center gap-1.5 text-xs text-success">
              <CheckCircle2 className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
              <span>
                {t('exclusive.none_active', 'No other mods are currently enabled for this object.')}
              </span>
            </div>
          ) : (
            <ul className="custom-scrollbar max-h-40 space-y-1 overflow-y-auto pr-1 text-xs text-base-content/85">
              {enabledModNames.map((name) => (
                <li
                  key={name}
                  className="truncate rounded-md border border-base-content/10 bg-base-100 px-2.5 py-1.5 font-medium"
                  title={name}
                >
                  {name}
                </li>
              ))}
            </ul>
          )}
        </div>

        <div className="modal-action mt-5 flex items-center justify-end gap-2">
          <button type="button" disabled={busy} onClick={onCancel} className="btn btn-ghost btn-sm">
            {cancelLabel}
          </button>
          <button
            type="button"
            disabled={busy}
            onClick={onConfirm}
            className="btn btn-primary btn-sm gap-1.5"
          >
            {busy && <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />}
            <span>{confirmLabel}</span>
          </button>
        </div>
      </div>
    </dialog>
  );
}
