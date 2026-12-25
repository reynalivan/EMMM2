import { formatAppError } from '../../../../shared/lib/appError';
import { useState, useRef } from 'react';
import { ExternalLink, RotateCcw, Terminal } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useSettings } from '@/entities/settings';
import { commands } from '../../../../shared/api/tauri/bindings';
import { OPEN_LOG_DRAWER_EVENT } from '@/shared/lib/logLevel';
import { useToastStore } from '@/shared/ui/toast';
import { useAppStore } from '@/app/store';
import { SettingsSection } from '../SettingsLayout';
import { BackupPortabilitySection } from './BackupPortabilitySection';
import { MaintenanceCachesSection } from './MaintenanceCachesSection';
import { MaintenanceDialogs } from './MaintenanceDialogs';

const MAINTENANCE_CARD_CLASS =
  'rounded-xl border border-base-content/10 bg-base-200/25 px-5 py-4 [&>section]:py-4 [&>section:first-child]:pt-0 [&>section:last-child]:pb-0';

const MAINTENANCE_DANGER_CARD_CLASS =
  'rounded-xl border border-error/30 bg-error/[0.04] px-5 py-4 [&>section]:py-4 [&>section:first-child]:pt-0 [&>section:last-child]:pb-0';

export default function MaintenanceTab() {
  const { t } = useTranslation(['settings', 'common', 'layout']);
  const { settings, runMaintenance } = useSettings();
  const addToast = useToastStore((state) => state.addToast);
  const activeGameId = useAppStore((state) => state.activeGameId);
  const activeGame = settings?.games?.find((game) => game.id === activeGameId) ?? null;
  const [isProcessing, setIsProcessing] = useState(false);
  const resetModalRef = useRef<HTMLDialogElement>(null);
  const cleanEmptyModalRef = useRef<HTMLDialogElement>(null);

  const handleOpenLogFolder = async () => {
    try {
      await commands.openLogFolder();
    } catch (error) {
      console.error(error);
      addToast('error', t('settings:logs.folder_failed', { error: formatAppError(error) }));
    }
  };

  const handleOpenLogViewer = () => {
    window.dispatchEvent(new CustomEvent(OPEN_LOG_DRAWER_EVENT));
  };

  const handleMaintenance = () => {
    setIsProcessing(true);
    runMaintenance(undefined, {
      onSuccess: () => setIsProcessing(false),
      onError: () => setIsProcessing(false),
    });
  };

  const handleClearAllCaches = async () => {
    setIsProcessing(true);
    try {
      const thumbCount = await commands.clearOldThumbnails();
      let translationCleared = false;
      if (typeof commands.clearTranslationCacheCmd === 'function') {
        await commands.clearTranslationCacheCmd();
        translationCleared = true;
      }
      addToast(
        'success',
        translationCleared
          ? `Cleared ${thumbCount} old thumbnails and translation cache.`
          : t('layout:maintenance.clear_success', { count: thumbCount }),
      );
    } catch (e) {
      console.error(e);
      addToast('error', t('settings:maintenance.clear_failed', { error: formatAppError(e) }));
    } finally {
      setIsProcessing(false);
    }
  };

  const handleResetDatabase = async () => {
    resetModalRef.current?.close();
    setIsProcessing(true);
    try {
      await commands.resetDatabase();
      // Clear Zustand persisted state from localStorage
      localStorage.removeItem('vibecode-storage');
      addToast('success', t('settings:maintenance.reset_success'));
      window.location.reload();
    } catch (e) {
      console.error(e);
      addToast('error', t('settings:maintenance.reset_failed', { error: formatAppError(e) }));
      setIsProcessing(false);
    }
  };

  return (
    <div className="space-y-6 pt-1 pb-4">
      <section className="space-y-2.5">
        <h3 className="px-1 text-xs font-semibold uppercase tracking-wide text-base-content/55">
          {t('settings:maintenance.zone_cleanup')}
        </h3>
        <div className={MAINTENANCE_CARD_CLASS}>
          <SettingsSection
            id="system-maintenance-heading"
            title={t('settings:maintenance.system_title')}
            description={t('settings:maintenance.system_desc')}
            action={
              <button
                className="btn btn-primary btn-sm shrink-0 whitespace-nowrap"
                onClick={handleMaintenance}
                disabled={isProcessing}
              >
                {t('settings:maintenance.run_maintenance')}
              </button>
            }
          />

          <MaintenanceCachesSection
            isProcessing={isProcessing}
            onClearAllCaches={() => void handleClearAllCaches()}
          />
        </div>
      </section>

      <section className="space-y-2.5">
        <h3 className="px-1 text-xs font-semibold uppercase tracking-wide text-base-content/55">
          {t('settings:maintenance.zone_backups')}
        </h3>
        <div className={MAINTENANCE_CARD_CLASS}>
          <BackupPortabilitySection />
        </div>
      </section>

      <section className="space-y-2.5">
        <h3 className="px-1 text-xs font-semibold uppercase tracking-wide text-base-content/55">
          {t('settings:logs.title')}
        </h3>
        <div className={MAINTENANCE_CARD_CLASS}>
          <SettingsSection
            id="logs-heading"
            title={t('settings:logs.title')}
            className="[&>div]:sm:items-center"
            action={
              <div className="flex flex-wrap items-center gap-2">
                <button
                  type="button"
                  className="btn btn-primary btn-sm gap-2 whitespace-nowrap"
                  onClick={handleOpenLogViewer}
                >
                  <Terminal size={14} aria-hidden="true" />
                  {t('settings:logs.open_viewer')}
                </button>
                <button
                  type="button"
                  className="btn btn-outline btn-sm gap-2 whitespace-nowrap"
                  onClick={() => void handleOpenLogFolder()}
                >
                  <ExternalLink size={14} aria-hidden="true" />
                  {t('settings:logs.open_folder')}
                </button>
              </div>
            }
          />
        </div>
      </section>

      <section className="space-y-2.5">
        <h3 className="px-1 text-xs font-semibold uppercase tracking-wide text-error/75">
          {t('settings:maintenance.zone_danger', 'Danger zone')}
        </h3>
        <div className={MAINTENANCE_DANGER_CARD_CLASS}>
          <SettingsSection
            id="reset-heading"
            title={t('settings:maintenance.danger_title')}
            description={`${t('settings:maintenance.danger_desc')} ${t('settings:maintenance.danger_info')}`}
            action={
              <button
                id="btn-reset-database"
                className="btn btn-error btn-sm shrink-0 gap-2 whitespace-nowrap"
                onClick={() => resetModalRef.current?.showModal()}
                disabled={isProcessing}
              >
                <RotateCcw size={16} />
                {t('settings:maintenance.reset_btn')}
              </button>
            }
          />
        </div>
      </section>

      <MaintenanceDialogs
        cleanEmptyModalRef={cleanEmptyModalRef}
        resetModalRef={resetModalRef}
        activeGameLabel={activeGame?.name ?? activeGameId ?? ''}
        isProcessing={isProcessing}
        emptyFolders={[]}
        selectedEmptyPaths={new Set()}
        onToggleEmptyFolder={() => undefined}
        onConfirmCleanEmpty={() => undefined}
        onConfirmResetDatabase={handleResetDatabase}
      />
    </div>
  );
}
