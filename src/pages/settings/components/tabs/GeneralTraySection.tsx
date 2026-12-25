import { useAppStore } from '@/app/store';
import type { AppSettings } from '@/shared/api/tauri/bindings.gen';
import { formatAppError } from '@/shared/lib/appError';
import { useToastStore } from '@/shared/ui/toast';
import { useTranslation } from 'react-i18next';
import { SettingsRow, SettingsSection } from '../SettingsLayout';

interface GeneralTraySectionProps {
  settings: AppSettings | undefined;
  saveSettingsAsync: (next: AppSettings) => Promise<AppSettings>;
  autoCloseLauncher: boolean;
  onAutoCloseLauncherChange: (checked: boolean) => void;
}

export function GeneralTraySection({
  settings,
  saveSettingsAsync,
  autoCloseLauncher,
  onAutoCloseLauncherChange,
}: GeneralTraySectionProps) {
  const { t } = useTranslation(['settings']);
  const addToast = useToastStore((state) => state.addToast);

  const updateTray = (patch: Partial<NonNullable<AppSettings['tray']>>) => {
    if (!settings) return;
    const minimize = patch.minimize_to_tray ?? settings.tray?.minimize_to_tray ?? false;
    const close = patch.close_to_tray ?? settings.tray?.close_to_tray ?? false;
    const osNotifications =
      patch.os_notifications_enabled ?? settings.tray?.os_notifications_enabled ?? true;
    void saveSettingsAsync({
      ...settings,
      tray: {
        // Tray icon stays visible automatically whenever either hide-to-tray option is enabled.
        show_tray_icon: minimize || close,
        minimize_to_tray: minimize,
        close_to_tray: close,
        os_notifications_enabled: osNotifications,
      },
    }).catch((err) => addToast('error', formatAppError(err)));
  };

  const minimizeToTray = settings?.tray?.minimize_to_tray ?? false;
  const closeToTray = settings?.tray?.close_to_tray ?? false;
  const osNotificationsEnabled = settings?.tray?.os_notifications_enabled ?? true;

  return (
    <SettingsSection
      id="system-tray-heading"
      title={t('general.behavior.title')}
      description={t('settings:tray.desc')}
    >
      <SettingsRow
        label={t('general.behavior.auto_close')}
        description={t('general.behavior.auto_close_desc')}
        control={
          <input
            type="checkbox"
            aria-label={t('general.behavior.auto_close')}
            className="toggle toggle-primary toggle-sm"
            checked={autoCloseLauncher}
            onChange={(event) => onAutoCloseLauncherChange(event.target.checked)}
          />
        }
      />
      <div className="border-t border-base-300/70">
        <SettingsRow
          label={t('settings:tray.close_label')}
          control={
            <input
              type="checkbox"
              className="toggle toggle-sm toggle-primary"
              checked={closeToTray}
              disabled={!settings}
              onChange={(e) => updateTray({ close_to_tray: e.target.checked })}
            />
          }
        />
      </div>
      <div className="border-t border-base-300/70">
        <SettingsRow
          label={t('settings:tray.os_notifications_label', 'OS background notifications')}
          description={t(
            'settings:tray.os_notifications_desc',
            'Show lightweight native notifications when hotkey or sync events happen while EMMM is hidden.',
          )}
          control={
            <input
              type="checkbox"
              className="toggle toggle-sm toggle-primary"
              checked={osNotificationsEnabled}
              disabled={!settings}
              onChange={(e) => updateTray({ os_notifications_enabled: e.target.checked })}
            />
          }
        />
      </div>
      {(minimizeToTray || closeToTray) && !settings?.overlay?.enabled && (
        <div className="border-t border-base-300/70 px-4 py-2">
          <button
            type="button"
            className="link link-primary text-xs"
            onClick={() => useAppStore.getState().setSettingsTab('hotkeys')}
          >
            {t('settings:tray.overlay_hint_link')}
          </button>
        </div>
      )}
    </SettingsSection>
  );
}
