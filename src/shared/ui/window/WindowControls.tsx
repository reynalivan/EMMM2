import { useEffect, useState } from 'react';
import { Copy, Minus, Square, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { getCurrentWindow } from '@tauri-apps/api/window';

function hasTauriWindow(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

interface WindowControlsProps {
  hideDivider?: boolean;
}

export function WindowControls({ hideDivider = false }: WindowControlsProps = {}) {
  const { t } = useTranslation(['layout', 'common']);
  const [isMaximized, setIsMaximized] = useState(false);

  useEffect(() => {
    if (!hasTauriWindow()) return;
    let active = true;
    const appWindow = getCurrentWindow();

    const syncMaximized = () => {
      void appWindow
        .isMaximized()
        .then((value) => {
          if (active) setIsMaximized(value);
        })
        .catch((error) => {
          console.warn('Failed to query window maximized state:', error);
        });
    };

    syncMaximized();
    let unlisten: (() => void) | undefined;
    void appWindow
      .onResized(syncMaximized)
      .then((fn) => {
        if (active) {
          unlisten = fn;
        } else {
          fn();
        }
      })
      .catch((error) => {
        console.warn('Failed to subscribe to window resize events:', error);
      });

    return () => {
      active = false;
      unlisten?.();
    };
  }, []);

  if (!hasTauriWindow()) {
    return null;
  }

  const appWindow = getCurrentWindow();

  return (
    <>
      {!hideDivider && (
        <div className="mx-0.5 hidden h-5 w-px bg-base-content/12 sm:block" aria-hidden="true" />
      )}
      <div
        className="flex shrink-0 items-center"
        aria-label={t('layout:window_controls.label', 'Window controls')}
        data-testid="window-controls"
      >
        <button
          type="button"
          aria-label={t('layout:window_controls.minimize_label', 'Minimize window')}
          title={t('layout:window_controls.minimize', 'Minimize')}
          className="flex h-8 w-9 items-center justify-center rounded-md text-base-content/65 transition-colors hover:bg-base-content/10 hover:text-base-content"
          onClick={() => void appWindow.minimize()}
        >
          <Minus size={14} strokeWidth={1.75} aria-hidden="true" />
        </button>
        <button
          type="button"
          aria-label={isMaximized ? 'Restore window' : 'Maximize window'}
          title={isMaximized ? 'Restore' : 'Maximize'}
          className="flex h-8 w-9 items-center justify-center rounded-md text-base-content/65 transition-colors hover:bg-base-content/10 hover:text-base-content"
          onClick={() => void appWindow.toggleMaximize()}
        >
          {isMaximized ? (
            <Copy size={12} strokeWidth={1.75} aria-hidden="true" />
          ) : (
            <Square size={12} strokeWidth={1.75} aria-hidden="true" />
          )}
        </button>
        <button
          type="button"
          aria-label={t('layout:window_controls.close_label', 'Close window')}
          title={t('common:actions.close', 'Close')}
          className="flex h-8 w-9 items-center justify-center rounded-md text-base-content/65 transition-colors hover:bg-error hover:text-error-content"
          onClick={() => void appWindow.close()}
        >
          <X size={14} strokeWidth={1.75} aria-hidden="true" />
        </button>
      </div>
    </>
  );
}
