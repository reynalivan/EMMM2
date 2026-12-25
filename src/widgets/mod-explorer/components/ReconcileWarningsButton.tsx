import { useEffect, useRef, useState } from 'react';
import { AlertTriangle, Check, Copy, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useAppStore } from '@/app/store';
import type { DiskReconcileWarning } from '@/shared/api/tauri/bindings';
import { LiquidSurface } from '@/shared/ui/liquid';

import { OPEN_RECONCILE_WARNINGS_EVENT } from '@/shared/lib/committedMutationWarning';

const EMPTY_WARNINGS: DiskReconcileWarning[] = [];

export default function ReconcileWarningsButton() {
  const { t } = useTranslation(['common']);
  const activeGameId = useAppStore((state) => state.activeGameId);
  const warnings = useAppStore((state) =>
    activeGameId
      ? (state.diskReconcileByGame[activeGameId]?.warnings ?? EMPTY_WARNINGS)
      : EMPTY_WARNINGS,
  );
  const setDiskReconcileWarnings = useAppStore((state) => state.setDiskReconcileWarnings);
  const [open, setOpen] = useState(false);
  const [copied, setCopied] = useState(false);
  const containerRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const handleOpen = () => {
      if (warnings.length > 0) {
        setOpen(true);
      }
    };
    window.addEventListener(OPEN_RECONCILE_WARNINGS_EVENT, handleOpen);
    return () => window.removeEventListener(OPEN_RECONCILE_WARNINGS_EVENT, handleOpen);
  }, [warnings.length]);

  useEffect(() => {
    if (!open) return;
    const handlePointerDown = (event: MouseEvent) => {
      if (containerRef.current && !containerRef.current.contains(event.target as Node)) {
        setOpen(false);
      }
    };
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        setOpen(false);
      }
    };
    document.addEventListener('mousedown', handlePointerDown);
    document.addEventListener('keydown', handleKeyDown);
    return () => {
      document.removeEventListener('mousedown', handlePointerDown);
      document.removeEventListener('keydown', handleKeyDown);
    };
  }, [open]);

  if (warnings.length === 0) {
    return null;
  }

  const label =
    warnings.length === 1
      ? t('common:reconcile.issues_pill_one', { count: warnings.length })
      : t('common:reconcile.issues_pill', { count: warnings.length });

  const handleCopy = async () => {
    const text = warnings.map((entry) => `[${entry.kind}] ${entry.message}`).join('\n');
    try {
      await navigator.clipboard.writeText(text);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1500);
    } catch {
      // Clipboard may be unavailable in restricted WebView contexts.
    }
  };

  const handleDismissAll = () => {
    if (activeGameId) {
      setDiskReconcileWarnings(activeGameId, []);
    }
    setOpen(false);
  };

  return (
    <div ref={containerRef} className="relative shrink-0">
      <button
        type="button"
        data-testid="reconcile-warnings-pill"
        aria-expanded={open}
        aria-haspopup="dialog"
        aria-label={label}
        title={label}
        onClick={() => setOpen((prev) => !prev)}
        className="btn btn-xs h-8 gap-1 border border-warning/35 bg-warning/10 text-warning hover:border-warning/55 hover:bg-warning/20"
      >
        <AlertTriangle size={13} aria-hidden="true" />
        <span className="tabular-nums">{warnings.length}</span>
      </button>

      {open && (
        <LiquidSurface
          liquidRole="overlay"
          className="absolute right-0 top-full z-[var(--workspace-layer-popover)] mt-2 w-80 max-w-[calc(100vw-2rem)] rounded-xl border border-base-content/10 shadow-xl"
          contentClassName="p-3"
        >
          <div role="dialog" aria-label={t('common:reconcile.issues_title')}>
            <div className="mb-2 flex items-center justify-between gap-2">
              <div className="flex items-center gap-1.5 text-xs font-semibold text-base-content">
                <AlertTriangle size={13} className="text-warning" aria-hidden="true" />
                <span>{t('common:reconcile.issues_title')}</span>
              </div>
              <div className="flex items-center gap-1">
                <button
                  type="button"
                  className="btn btn-ghost btn-xs gap-1"
                  onClick={() => void handleCopy()}
                  aria-label={t('common:reconcile.issues_copy')}
                >
                  {copied ? <Check size={12} className="text-success" /> : <Copy size={12} />}
                  <span className="text-[11px]">
                    {copied
                      ? t('common:reconcile.issues_copied')
                      : t('common:reconcile.issues_copy')}
                  </span>
                </button>
                <button
                  type="button"
                  className="btn btn-ghost btn-xs btn-square"
                  onClick={() => setOpen(false)}
                  aria-label={t('common:actions.close')}
                >
                  <X size={13} />
                </button>
              </div>
            </div>

            <ul className="flex max-h-56 flex-col gap-2 overflow-auto pr-1">
              {warnings.map((entry, index) => (
                <li
                  key={`${entry.kind}-${index}`}
                  className="rounded-lg border border-warning/25 bg-warning/8 p-2 text-xs"
                >
                  <div className="mb-0.5 font-semibold text-warning">
                    {t(`common:reconcile.warning_kind.${entry.kind}`, { defaultValue: entry.kind })}
                  </div>
                  <p className="break-words text-base-content/85">{entry.message}</p>
                </li>
              ))}
            </ul>

            <div className="mt-2 flex justify-end border-t border-base-content/10 pt-2">
              <button
                type="button"
                className="btn btn-ghost btn-xs text-base-content/70 hover:text-base-content"
                onClick={handleDismissAll}
              >
                {t('common:actions.dismiss')}
              </button>
            </div>
          </div>
        </LiquidSurface>
      )}
    </div>
  );
}
