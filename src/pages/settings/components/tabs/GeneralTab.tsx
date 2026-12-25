import { useAppStore } from '@/app/store';
import { useCustomThemes, useSettings } from '@/entities/settings';
import { commands } from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import {
  THEME_OPTIONS,
  normalizeThemeSetting,
  resolveTheme,
  type ThemeSetting,
} from '../../../../shared/lib/themeOptions';
import { useTranslation } from 'react-i18next';
import { useEffect, useState } from 'react';
import { SettingsRow, SettingsSection } from '../SettingsLayout';
import { DisplayComfortSection } from './DisplayComfortSection';
import { GeneralSystemSection } from './GeneralSystemSection';
import { GeneralTraySection } from './GeneralTraySection';
import { open as openDialog } from '@tauri-apps/plugin-dialog';
import { useToastStore } from '@/shared/ui/toast';

const IMPORT_THEME_OPTION = '__import_theme__';

const LANGUAGE_OPTIONS = [
  { value: 'en', flag: '🇺🇸' },
  { value: 'id', flag: '🇮🇩' },
  { value: 'zh', flag: '🇨🇳' },
  { value: 'ko', flag: '🇰🇷' },
  { value: 'ja', flag: '🇯🇵' },
] as const;

export default function GeneralTab() {
  const autoCloseLauncher = useAppStore((state) => state.autoCloseLauncher);
  const setAutoCloseLauncher = useAppStore((state) => state.setAutoCloseLauncher);
  const { settings, saveSettingsAsync, updateTheme, updateLanguage, setTelemetryEnabled } =
    useSettings();
  const {
    customThemes,
    customThemeIds,
    error: customThemesError,
    refreshing: customThemesRefreshing,
    refreshCustomThemes,
  } = useCustomThemes();
  const { t } = useTranslation(['settings', 'common']);
  const addToast = useToastStore((state) => state.addToast);
  const [isImportingTheme, setIsImportingTheme] = useState(false);
  const [isExportingThemeTemplate, setIsExportingThemeTemplate] = useState(false);
  const [themeImportStatus, setThemeImportStatus] = useState<string | null>(null);

  const selectedTheme = normalizeThemeSetting(settings?.theme, customThemeIds);
  const isSelectedThemeListed =
    THEME_OPTIONS.some((option) => option.value === selectedTheme) ||
    customThemes.some((theme) => theme.id === selectedTheme);

  useEffect(() => {
    const prefersDark =
      typeof window !== 'undefined' &&
      typeof window.matchMedia === 'function' &&
      window.matchMedia('(prefers-color-scheme: dark)').matches;
    document.documentElement.setAttribute('data-theme', resolveTheme(selectedTheme, prefersDark));
  }, [selectedTheme]);

  const handleThemeChange = (value: string) => {
    if (value === IMPORT_THEME_OPTION) {
      void handleImportTheme();
      return;
    }
    updateTheme.mutate(normalizeThemeSetting(value as ThemeSetting));
  };

  const handleLanguageChange = (value: string) => {
    updateLanguage.mutate(value);
  };

  const handleImportTheme = async () => {
    setIsImportingTheme(true);
    setThemeImportStatus(null);
    try {
      const theme = await commands.importCustomTheme();
      if (!theme) return;
      await refreshCustomThemes();
      setThemeImportStatus(
        t('general.appearance.import_success', { defaultValue: `Imported ${theme.label}.` }),
      );
    } catch (cause) {
      setThemeImportStatus(
        t('general.appearance.import_error', {
          defaultValue: `Could not import theme: ${formatAppError(cause)}`,
        }),
      );
    } finally {
      setIsImportingTheme(false);
    }
  };

  const handleExportThemeTemplate = async () => {
    setIsExportingThemeTemplate(true);
    try {
      const fileName = await commands.exportCustomThemeTemplate();
      if (fileName) {
        addToast('success', t('general.appearance.export_success', { name: fileName }));
      }
    } catch (cause) {
      addToast('error', t('general.appearance.export_failed', { error: formatAppError(cause) }));
    } finally {
      setIsExportingThemeTemplate(false);
    }
  };

  return (
    <div>
      <SettingsSection id="appearance-heading" title={t('general.appearance.title')}>
        <SettingsRow
          label={t('general.appearance.theme_select')}
          description={
            <>
              {t(
                'general.appearance.download_template_hint',
                'JSON templates include liquid and background settings.',
              )}{' '}
              <button
                type="button"
                className="link link-primary inline text-xs font-medium align-baseline"
                disabled={isExportingThemeTemplate}
                onClick={() => void handleExportThemeTemplate()}
              >
                {isExportingThemeTemplate
                  ? t('common:status.loading')
                  : t('general.appearance.download_template', 'Download template')}
              </button>
            </>
          }
          control={
            <select
              id="theme-select"
              aria-label={t('general.appearance.theme_select')}
              className="select select-bordered select-sm w-full theme-controller sm:w-72"
              value={selectedTheme}
              onChange={(event) => handleThemeChange(event.target.value)}
              disabled={updateTheme.isPending || isImportingTheme || !settings}
            >
              {!isSelectedThemeListed && <option value={selectedTheme}>{selectedTheme}</option>}
              <optgroup label={t('general.appearance.groups.builtin')}>
                {THEME_OPTIONS.map((option) => (
                  <option key={option.value} value={option.value}>
                    {t(option.labelKey)}
                  </option>
                ))}
              </optgroup>
              {customThemes.length > 0 && (
                <optgroup label={t('general.appearance.groups.custom')}>
                  {customThemes.map((theme) => (
                    <option key={theme.id} value={theme.id}>
                      {theme.label}
                    </option>
                  ))}
                </optgroup>
              )}
              <option value={IMPORT_THEME_OPTION}>
                {isImportingTheme
                  ? t('common:status.loading')
                  : `+ ${t('general.appearance.import_theme', 'Import theme')}`}
              </option>
            </select>
          }
        />
        {customThemesError && (
          <div className="mb-3 flex items-center gap-3 text-sm text-error" role="alert">
            <span className="min-w-0 flex-1">{formatAppError(customThemesError)}</span>
            <button
              type="button"
              className="btn btn-ghost btn-sm"
              disabled={customThemesRefreshing}
              onClick={() => void refreshCustomThemes()}
            >
              {customThemesRefreshing ? t('common:status.loading') : t('common:actions.retry')}
            </button>
          </div>
        )}
        {themeImportStatus && (
          <p className="mb-2 text-right text-xs text-base-content/70" role="status">
            {themeImportStatus}
          </p>
        )}
        <div className="mt-2 border-t border-base-300/70 pt-1">
          <SettingsRow
            label={t('general.language.label')}
            control={
              <select
                aria-label={t('general.language.label')}
                className="select select-bordered select-sm w-full sm:w-72"
                value={settings?.language || 'en'}
                onChange={(event) => handleLanguageChange(event.target.value)}
                disabled={updateLanguage.isPending || !settings}
              >
                {LANGUAGE_OPTIONS.map(({ value, flag }) => (
                  <option key={value} value={value}>
                    {flag} {t(`general.language.options.${value}`)}
                  </option>
                ))}
              </select>
            }
          />
        </div>
        <div className="mt-2 border-t border-base-300/70 pt-1">
          <DisplayComfortSection embedded />
        </div>
      </SettingsSection>

      <GeneralTraySection
        settings={settings}
        saveSettingsAsync={saveSettingsAsync}
        autoCloseLauncher={autoCloseLauncher}
        onAutoCloseLauncherChange={setAutoCloseLauncher}
      />

      <SettingsSection id="capture-folder-heading" title={t('settings:screenshot_capture.label')}>
        <SettingsRow
          label={t('settings:screenshot_capture.label')}
          description={t('settings:screenshot_capture.desc')}
          control={
            <div className="flex items-center gap-1.5">
              <input
                type="text"
                readOnly
                value={
                  settings?.screenshot_capture_dir?.trim() ||
                  t('settings:screenshot_capture.default_placeholder', 'Pictures\\Screenshots')
                }
                aria-label={t('settings:screenshot_capture.label')}
                className="input input-bordered input-xs w-56 font-mono text-base-content/85"
              />
              <button
                type="button"
                className="btn btn-xs btn-neutral"
                onClick={() => {
                  if (!settings) return;
                  void openDialog({ directory: true, multiple: false }).then(async (picked) => {
                    if (typeof picked !== 'string' || !picked.trim()) return;
                    try {
                      await saveSettingsAsync({
                        ...settings,
                        screenshot_capture_dir: picked,
                      });
                      addToast('success', t('settings:screenshot_capture.saved'));
                    } catch (err) {
                      addToast('error', formatAppError(err));
                    }
                  });
                }}
              >
                {t('common:actions.browse')}
              </button>
              {settings?.screenshot_capture_dir && (
                <button
                  type="button"
                  className="btn btn-xs btn-ghost"
                  onClick={() => {
                    if (!settings) return;
                    void saveSettingsAsync({
                      ...settings,
                      screenshot_capture_dir: null,
                    })
                      .then(() => addToast('success', t('settings:screenshot_capture.reset_ok')))
                      .catch((err) => addToast('error', formatAppError(err)));
                  }}
                >
                  {t('settings:screenshot_capture.reset')}
                </button>
              )}
            </div>
          }
        />
      </SettingsSection>

      <GeneralSystemSection
        settings={settings}
        telemetryPending={setTelemetryEnabled.isPending}
        onToggleTelemetry={(enabled) => setTelemetryEnabled.mutate(enabled)}
      />
    </div>
  );
}
