import { useQuery } from '@tanstack/react-query';
import { open as openDialog } from '@tauri-apps/plugin-dialog';
import { FolderInput, FolderOpen, Trash2 } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useSettings } from '@/entities/settings';
import { invalidateMod3dSceneCache } from '@/features/mod-3d-viewer/@x/pages';
import { commands } from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { formatBytes } from '@/shared/lib/utils/formatters';
import { useToastStore } from '@/shared/ui/toast';
import { SettingsSection } from '../SettingsLayout';

export default function IntegrationsTab() {
  const { t } = useTranslation('settings');
  const addToast = useToastStore((state) => state.addToast);
  const { settings, setMod3dBaseAssetsConfig } = useSettings();
  const activeGameId = settings?.active_game_id ?? settings?.games?.[0]?.id ?? null;
  const baseAssetsDir = settings?.external_tools?.mod_3d_base_assets_dir ?? null;
  const autoDownloadBaseAssets =
    settings?.external_tools?.mod_3d_auto_download_base_assets ?? false;
  const baseAssetsPresence = useQuery({
    queryKey: ['mod-3d-base-assets-dir-exists', baseAssetsDir],
    queryFn: () => commands.checkConfiguredPathExistsCmd({ kind: 'mod_3d_base_assets_dir' }),
    enabled: baseAssetsDir !== null,
    retry: false,
  });
  const cacheStatsQuery = useQuery({
    queryKey: ['mod-3d-base-assets-cache-stats'],
    queryFn: () => commands.getMod3dBaseAssetsCacheStatsCmd(),
    retry: false,
  });

  const handleSelectBaseAssetsDir = async () => {
    try {
      const selected = await openDialog({
        directory: true,
        multiple: false,
      });

      if (typeof selected === 'string') {
        await setMod3dBaseAssetsConfig.mutateAsync({
          dir: selected,
          autoDownload: autoDownloadBaseAssets,
        });
        invalidateMod3dSceneCache();
      }
    } catch (error) {
      addToast(
        'error',
        t('integrations.base_assets.picker_error', { error: formatAppError(error) }),
      );
    }
  };

  const handleImportFrameDump = async () => {
    if (!activeGameId) {
      addToast('error', t('integrations.base_assets.no_active_game'));
      return;
    }
    try {
      const selected = await openDialog({
        directory: true,
        multiple: false,
      });
      if (typeof selected !== 'string') {
        return;
      }
      const folderName =
        selected
          .replace(/[\\/]+$/, '')
          .split(/[\\/]/)
          .pop() || 'Character';
      const result = await commands.importMod3dFaceFromFrameDumpCmd(
        activeGameId,
        folderName,
        selected,
        null,
      );
      invalidateMod3dSceneCache();
      void cacheStatsQuery.refetch();
      addToast(
        'success',
        t('integrations.base_assets.import_success', {
          count: result.imported_files,
          character: result.character_name,
        }),
      );
    } catch (error) {
      addToast(
        'error',
        t('integrations.base_assets.import_failed', { error: formatAppError(error) }),
      );
    }
  };

  const handleClearCache = async () => {
    try {
      const count = await commands.clearMod3dBaseAssetsCacheCmd();
      invalidateMod3dSceneCache();
      void cacheStatsQuery.refetch();
      addToast('success', t('integrations.base_assets.cache_cleared', { count }));
    } catch (error) {
      addToast(
        'error',
        t('integrations.base_assets.cache_clear_failed', { error: formatAppError(error) }),
      );
    }
  };

  const handleToggleAutoDownload = (checked: boolean) => {
    setMod3dBaseAssetsConfig.mutate({
      dir: baseAssetsDir,
      autoDownload: checked,
    });
    invalidateMod3dSceneCache();
  };

  const isBaseAssetsMissing = baseAssetsDir !== null && baseAssetsPresence.data === false;
  const baseAssetsStatus = baseAssetsDir
    ? isBaseAssetsMissing
      ? t('integrations.base_assets.status.missing')
      : baseAssetsPresence.isLoading
        ? t('integrations.base_assets.status.checking')
        : t('integrations.base_assets.status.configured')
    : t('integrations.base_assets.status.not_configured');
  const cacheStats = cacheStatsQuery.data;

  return (
    <div>
      <SettingsSection id="integrations-heading" title={t('integrations.title')}>
        <article className="space-y-3">
          <div className="flex flex-col gap-2 sm:flex-row sm:items-start sm:justify-between">
            <div>
              <h3 className="flex items-center gap-2 font-semibold">
                <FolderOpen size={18} />
                {t('integrations.base_assets.title')}
              </h3>
              <p className="mt-1 max-w-2xl text-xs leading-5 text-base-content/60">
                {t('integrations.base_assets.description')}
              </p>
            </div>
            {baseAssetsDir && (
              <span
                className={`badge shrink-0 ${isBaseAssetsMissing ? 'badge-warning' : 'badge-success'}`}
                data-testid="base-assets-status"
              >
                {baseAssetsStatus}
              </span>
            )}
          </div>

          <label className="flex max-w-2xl cursor-pointer items-start gap-3 rounded-lg border border-base-300 p-3">
            <input
              type="checkbox"
              className="checkbox checkbox-sm mt-0.5"
              checked={autoDownloadBaseAssets}
              onChange={(e) => handleToggleAutoDownload(e.target.checked)}
              disabled={setMod3dBaseAssetsConfig.isPending}
            />
            <span className="text-xs leading-5">
              <span className="block font-medium text-base-content">
                {t('integrations.base_assets.auto_download_label')}
              </span>
              <span className="block text-base-content/60">
                {t('integrations.base_assets.auto_download_desc')}
              </span>
            </span>
          </label>

          <details
            open={baseAssetsDir !== null}
            className="max-w-2xl rounded-lg border border-base-300 bg-base-200/30 p-3"
          >
            <summary className="cursor-pointer select-none text-xs font-medium text-base-content/80">
              {t('integrations.base_assets.advanced_toggle')}
            </summary>

            <div className="mt-3 space-y-3">
              {!baseAssetsDir && (
                <span className="badge badge-ghost badge-sm" data-testid="base-assets-status">
                  {baseAssetsStatus}
                </span>
              )}

              {baseAssetsDir && (
                <div className="border-l-2 border-base-300 pl-3">
                  <p className="text-xs font-medium text-base-content/60">
                    {t('integrations.base_assets.path')}
                  </p>
                  <p className="mt-1 break-all font-mono text-xs" data-testid="base-assets-path">
                    {baseAssetsDir}
                  </p>
                </div>
              )}

              <div className="flex flex-wrap gap-2">
                <button
                  type="button"
                  className="btn btn-primary btn-sm"
                  onClick={() => void handleSelectBaseAssetsDir()}
                  disabled={setMod3dBaseAssetsConfig.isPending}
                >
                  {baseAssetsDir
                    ? t('integrations.base_assets.replace')
                    : t('integrations.base_assets.select_folder')}
                </button>
                <button
                  type="button"
                  className="btn btn-outline btn-sm gap-2"
                  onClick={() => void handleImportFrameDump()}
                  disabled={!activeGameId}
                >
                  <FolderInput size={15} />
                  {t('integrations.base_assets.import_face_btn')}
                </button>
                {baseAssetsDir && (
                  <button
                    type="button"
                    className="btn btn-ghost btn-sm gap-2 text-error hover:bg-error/10 hover:text-error"
                    onClick={() => {
                      setMod3dBaseAssetsConfig.mutate({
                        dir: null,
                        autoDownload: autoDownloadBaseAssets,
                      });
                      invalidateMod3dSceneCache();
                    }}
                    disabled={setMod3dBaseAssetsConfig.isPending}
                  >
                    <Trash2 size={15} />
                    {t('integrations.base_assets.remove')}
                  </button>
                )}
              </div>

              {cacheStats && (
                <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-base-300 bg-base-100/60 px-3 py-2 text-xs text-base-content/70">
                  <span data-testid="base-assets-cache-summary">
                    {t('integrations.base_assets.cache_summary', {
                      characters: cacheStats.character_count,
                      files: cacheStats.file_count,
                      size: formatBytes(cacheStats.total_bytes),
                    })}
                  </span>
                  {cacheStats.file_count > 0 && (
                    <button
                      type="button"
                      className="btn btn-ghost btn-xs gap-1 text-error hover:bg-error/10 hover:text-error"
                      onClick={() => void handleClearCache()}
                    >
                      <Trash2 size={13} />
                      {t('integrations.base_assets.cache_clear_btn')}
                    </button>
                  )}
                </div>
              )}
            </div>
          </details>
        </article>
      </SettingsSection>
    </div>
  );
}
