import { useTranslation } from 'react-i18next';
import { commands } from '@/shared/api/tauri/bindings';
import { logger } from '@/shared/lib/logger';
import { RecoveryBackupActions } from '@/shared/ui/components/ui/RecoveryBackupActions';
import { WindowDragBar } from '@/shared/ui/window/WindowDragBar';

interface StartupRecoveryViewProps {
  startupError: string;
  isResettingStartupDb: boolean;
  onResetDb: () => void;
  onRetry: () => void;
}

export function StartupRecoveryView({
  startupError,
  isResettingStartupDb,
  onResetDb,
  onRetry,
}: StartupRecoveryViewProps) {
  const { t } = useTranslation('common');

  return (
    <div
      className="flex h-screen w-screen items-center justify-center bg-base-100 p-6"
      role="alert"
    >
      <WindowDragBar />
      <section className="w-full max-w-lg rounded-xl border border-error/30 bg-base-200 p-6 shadow-sm">
        <h1 className="text-lg font-semibold text-error">{t('startup_recovery.title')}</h1>
        <p className="mt-2 text-sm text-base-content/80">{t('startup_recovery.description')}</p>
        <p className="mt-3 rounded-md bg-base-300/70 p-3 font-mono text-xs text-base-content break-words">
          {startupError}
        </p>
        <div className="mt-5 flex flex-wrap justify-end gap-2">
          <button
            type="button"
            className="btn btn-ghost btn-sm"
            disabled={isResettingStartupDb}
            onClick={() =>
              void commands.openLogFolder().catch((error) => {
                void logger.warn(`startup-recovery: Failed to open log folder: ${String(error)}`);
              })
            }
          >
            {t('startup_recovery.open_logs')}
          </button>
          <button
            type="button"
            className="btn btn-outline btn-warning btn-sm"
            disabled={isResettingStartupDb}
            onClick={onResetDb}
          >
            {t('startup_recovery.reset_backup')}
          </button>
          <button
            type="button"
            className="btn btn-primary btn-sm"
            disabled={isResettingStartupDb}
            onClick={onRetry}
          >
            {t('startup_recovery.retry')}
          </button>
        </div>
        <RecoveryBackupActions disabled={isResettingStartupDb} onRestored={onRetry} />
      </section>
    </div>
  );
}
