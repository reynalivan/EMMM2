import { useQuery, useMutation, useQueryClient } from '@tanstack/react-query';
import { commands } from '@/shared/api/tauri/bindings';
import type { AppSettings, AiConfig, HotkeyConfig, KeyViewerConfig } from '../model/settings';
import { useToastStore } from '@/shared/ui/toast';
import { normalizeThemeSetting, type ThemeSetting } from '@/shared/lib/themeOptions';
import { changeAppLanguage } from '@/shared/i18n/config';
import { useTranslation } from 'react-i18next';
import { publishQueryScopes } from '@/shared/lib/queryRefresh';
import { settingsKeys, settingsQueryOptions, publishSettingsSnapshot } from './settingsQuery';
import { formatAppError } from '@/shared/lib/appError';
import { notifyCommittedMutationSyncWarning } from '@/shared/lib/committedMutationWarning';

// Re-export for consumers
export type { AppSettings, AiConfig };

async function persistSettings(settings: AppSettings): Promise<AppSettings> {
  const result = await commands.saveSettings(settings);
  notifyCommittedMutationSyncWarning(result);
  return result.settings;
}

export function useSettings() {
  const { t } = useTranslation(['settings', 'common', 'layout']);
  const queryClient = useQueryClient();
  const { addToast } = useToastStore();

  const settingsQuery = useQuery<AppSettings>(settingsQueryOptions);

  const saveSettingsMutation = useMutation({
    mutationFn: persistSettings,
    onSuccess: async (savedSettings) => {
      const previousSettings = queryClient.getQueryData<AppSettings>(settingsKeys.all);
      publishSettingsSnapshot(queryClient, savedSettings);
      const previousKeywords = previousSettings?.safety?.keywords ?? [];
      const savedKeywords = savedSettings.safety?.keywords ?? [];
      const keywordsChanged =
        previousKeywords.length !== savedKeywords.length ||
        previousKeywords.some((keyword, index) => keyword !== savedKeywords[index]);
      if (keywordsChanged) {
        await publishQueryScopes(queryClient, [
          'workspaceViewModel',
          'collections',
          'collectionRuntime',
        ]);
      }
      addToast('success', t('settings:toast.save_success'));
    },
    onError: (err) => {
      console.error(err);
      addToast(
        'error',
        t('settings:toast.save_failed', {
          error: formatAppError(err),
        }),
      );
    },
  });

  const maintenanceMutation = useMutation({
    mutationFn: () => commands.runMaintenance(),
    onSuccess: (data) => {
      addToast(
        'success',
        t('layout:maintenance.maintenance_success', {
          pruned: data,
        }),
      );
    },
    onError: (err) => {
      addToast(
        'error',
        t('layout:maintenance.failed', {
          error: formatAppError(err),
        }),
      );
    },
  });

  const aiConfigMutation = useMutation({
    mutationFn: async (newAiConfig: Partial<Pick<AiConfig, 'enabled' | 'base_url'>>) => {
      const currentSettings =
        queryClient.getQueryData<AppSettings>(settingsKeys.all) ?? settingsQuery.data;
      if (!currentSettings) throw new Error('Settings not loaded');
      const newSettings = {
        ...currentSettings,
        ai: { ...currentSettings.ai, ...newAiConfig },
      };
      return persistSettings(newSettings);
    },
    onSuccess: async (savedSettings) => {
      publishSettingsSnapshot(queryClient, savedSettings);
      await publishQueryScopes(queryClient, ['settings']);
    },
    onError: (err) => {
      console.error(err);
      addToast(
        'error',
        t('settings:toast.ai_failed', {
          error: formatAppError(err),
        }),
      );
    },
  });

  const setAiApiKey = async (apiKey: string) => {
    const savedSettings = await commands.setAiApiKey(apiKey);
    publishSettingsSnapshot(queryClient, savedSettings);
    return savedSettings;
  };

  const deleteAiApiKey = async () => {
    const savedSettings = await commands.deleteAiApiKey();
    publishSettingsSnapshot(queryClient, savedSettings);
    return savedSettings;
  };

  const updateThemeMutation = useMutation({
    mutationFn: async (theme: ThemeSetting) => {
      const currentSettings =
        queryClient.getQueryData<AppSettings>(settingsKeys.all) ?? settingsQuery.data;
      if (!currentSettings) throw new Error('Settings not loaded');

      const newSettings = {
        ...currentSettings,
        theme: normalizeThemeSetting(theme),
      };

      return persistSettings(newSettings);
    },
    onSuccess: async (savedSettings) => {
      publishSettingsSnapshot(queryClient, savedSettings);
      await publishQueryScopes(queryClient, ['settings']);
      addToast('success', t('settings:toast.theme_success'));
    },
    onError: (err) => {
      console.error(err);
      addToast(
        'error',
        t('settings:toast.theme_failed', {
          error: formatAppError(err),
        }),
      );
    },
  });

  const modViewerExecutableMutation = useMutation({
    mutationFn: (path: string | null) => commands.setModViewerExecutable(path),
    onSuccess: (savedSettings, path) => {
      publishSettingsSnapshot(queryClient, savedSettings);
      addToast(
        'success',
        t(
          path === null
            ? 'settings:integrations.mod_viewer.removed_success'
            : 'settings:integrations.mod_viewer.configured_success',
        ),
      );
    },
    onError: (err) => {
      console.error(err);
      addToast(
        'error',
        t('settings:integrations.mod_viewer.save_failed', { error: formatAppError(err) }),
      );
    },
  });

  const telemetryEnabledMutation = useMutation({
    mutationFn: (enabled: boolean) => commands.setTelemetryEnabled(enabled),
    onSuccess: async (savedSettings) => {
      publishSettingsSnapshot(queryClient, savedSettings);
      await publishQueryScopes(queryClient, ['settings']);
    },
    onError: (err) => {
      console.error(err);
      addToast('error', t('settings:diagnostics.save_failed', { error: formatAppError(err) }));
    },
  });

  const saveHotkeyConfiguration = async (
    expectedRevision: number,
    hotkeys: HotkeyConfig,
    keyviewer: KeyViewerConfig,
  ) => {
    const result = await commands.saveHotkeyConfiguration(expectedRevision, hotkeys, keyviewer);
    notifyCommittedMutationSyncWarning(result);
    publishSettingsSnapshot(queryClient, result.settings);
    await publishQueryScopes(queryClient, ['settings']);
    return result.settings;
  };

  return {
    settings: settingsQuery.data,
    isLoading: settingsQuery.isLoading,
    error: settingsQuery.error,
    saveSettings: saveSettingsMutation.mutate,
    saveSettingsAsync: saveSettingsMutation.mutateAsync,
    runMaintenance: maintenanceMutation.mutate,
    updateAiConfig: aiConfigMutation,
    setAiApiKey,
    deleteAiApiKey,
    updateTheme: updateThemeMutation,
    setModViewerExecutable: modViewerExecutableMutation,
    setTelemetryEnabled: telemetryEnabledMutation,
    saveHotkeyConfiguration,
    updateLanguage: useMutation({
      mutationFn: async (language: string) => {
        const currentSettings =
          queryClient.getQueryData<AppSettings>(settingsKeys.all) ?? settingsQuery.data;
        if (!currentSettings) throw new Error('Settings not loaded');
        const newSettings = {
          ...currentSettings,
          language,
        };
        const savedSettings = await persistSettings(newSettings);
        await changeAppLanguage(language);
        return savedSettings;
      },
      onSuccess: async (savedSettings) => {
        publishSettingsSnapshot(queryClient, savedSettings);
        await publishQueryScopes(queryClient, ['settings']);
        addToast('success', t('settings:toast.lang_success'));
      },
      onError: (err) => {
        console.error(err);
        addToast(
          'error',
          t('settings:toast.lang_failed', {
            error: formatAppError(err),
          }),
        );
      },
    }),
  };
}
