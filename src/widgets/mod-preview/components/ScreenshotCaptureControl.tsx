import { useEffect, useRef, useState } from 'react';
import { listen } from '@tauri-apps/api/event';
import { Camera, Square } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useSettingsValue } from '@/entities/settings';
import { commands } from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { useToastStore } from '@/shared/ui/toast';

interface ScreenshotCaptureControlProps {
  gameId: string;
  modPath: string;
  objectName: string;
  disabled?: boolean;
  onCapturedAndSaved: (savedPath: string) => void | Promise<void>;
}

interface CapturedPayload {
  game_id: string;
  mod_path: string;
  staged_path: string;
  file_name: string;
}

export function ScreenshotCaptureControl({
  gameId,
  modPath,
  objectName,
  disabled = false,
  onCapturedAndSaved,
}: ScreenshotCaptureControlProps) {
  const { t } = useTranslation(['preview']);
  const { settings } = useSettingsValue();
  const [capturing, setCapturing] = useState(false);
  // Read through refs so a parent re-render (new callback identity, title edits) can never
  // tear down the listeners and stop the backend capture session.
  const objectNameRef = useRef(objectName);
  const onCapturedAndSavedRef = useRef(onCapturedAndSaved);
  const translateRef = useRef(t);
  useEffect(() => {
    objectNameRef.current = objectName;
    onCapturedAndSavedRef.current = onCapturedAndSaved;
    translateRef.current = t;
  }, [objectName, onCapturedAndSaved, t]);
  const activeFolderLabel = settings?.screenshot_capture_dir?.trim() || 'Pictures\\Screenshots';

  useEffect(() => {
    if (typeof commands.getScreenshotCaptureStatus !== 'function') return;
    let active = true;
    void commands
      .getScreenshotCaptureStatus()
      .then((status) => {
        if (!active) return;
        setCapturing(
          Boolean(status?.active && status.game_id === gameId && status.mod_path === modPath),
        );
      })
      .catch(() => {
        // Ignore capture status probe failures in test/preview environments.
      });
    return () => {
      active = false;
    };
  }, [gameId, modPath]);

  useEffect(() => {
    if (!capturing) return;
    let disposed = false;
    let unlistenCaptured: (() => void) | undefined;
    let unlistenStopped: (() => void) | undefined;

    void listen<CapturedPayload>('preview:screenshot-captured', async (event) => {
      const payload = event.payload;
      if (payload.game_id !== gameId || payload.mod_path !== modPath) return;
      try {
        const savedPath = await commands.importStagedScreenshot(
          gameId,
          modPath,
          objectNameRef.current || 'Mod',
          payload.staged_path,
        );
        useToastStore
          .getState()
          .addToast(
            'success',
            translateRef.current('preview:capture.saved_toast', { name: payload.file_name }),
          );
        setCapturing(false);
        await commands.stopScreenshotCapture().catch((err) => {
          useToastStore.getState().addToast('error', formatAppError(err));
        });
        await onCapturedAndSavedRef.current(savedPath);
      } catch (err) {
        useToastStore.getState().addToast('error', formatAppError(err));
      }
    }).then((fn) => {
      if (disposed) fn();
      else unlistenCaptured = fn;
    });

    void listen('preview:screenshot-capture-stopped', () => {
      setCapturing(false);
    }).then((fn) => {
      if (disposed) fn();
      else unlistenStopped = fn;
    });

    return () => {
      disposed = true;
      unlistenCaptured?.();
      unlistenStopped?.();
      void commands.stopScreenshotCapture().catch(() => {
        // Component is unmounting; session teardown is best-effort.
      });
    };
  }, [capturing, gameId, modPath]);

  const toggle = async () => {
    if (capturing) {
      setCapturing(false);
      await commands.stopScreenshotCapture().catch((err) => {
        useToastStore.getState().addToast('error', formatAppError(err));
      });
      return;
    }
    try {
      await commands.startScreenshotCapture(gameId, modPath, null);
      setCapturing(true);
      useToastStore.getState().addToast('info', t('preview:capture.listening_toast'));
    } catch (err) {
      useToastStore.getState().addToast('error', formatAppError(err));
    }
  };

  return (
    <button
      type="button"
      className={`btn btn-xs h-7 min-h-7 gap-1.5 rounded-full px-2.5 text-xs font-medium shadow-sm ${
        capturing
          ? 'btn-error btn-outline animate-pulse motion-reduce:animate-none'
          : 'glass-surface border border-base-content/15 text-base-content/85 hover:border-primary hover:bg-primary hover:text-white'
      }`}
      disabled={disabled}
      onClick={() => void toggle()}
      title={`${capturing ? t('preview:capture.stop_tooltip') : t('preview:capture.start_tooltip')} (${activeFolderLabel})`}
    >
      {capturing ? (
        <Square size={11} aria-hidden="true" />
      ) : (
        <Camera size={12} aria-hidden="true" />
      )}
      <span>{capturing ? t('preview:capture.listening_btn') : t('preview:capture.btn')}</span>
    </button>
  );
}
