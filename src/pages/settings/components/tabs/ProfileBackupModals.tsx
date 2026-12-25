import type { Dispatch, RefObject, SetStateAction } from 'react';
import { Download } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type {
  GamePathRemapDto,
  ProfileBackupPreviewDto,
  ProfileBundleSelectionDto,
} from '@/shared/api/tauri/bindings';

export interface ProfileApplyFlags {
  apply_settings: boolean;
  apply_games: boolean;
  apply_collections: boolean;
  replace_existing_collections: boolean;
  apply_gb_links: boolean;
}

interface ExportProfileModalProps {
  dialogRef: RefObject<HTMLDialogElement | null>;
  exportSelection: ProfileBundleSelectionDto;
  setExportSelection: Dispatch<SetStateAction<ProfileBundleSelectionDto>>;
  includePreviewBackup?: boolean;
  onToggleIncludePreviewBackup?: (checked: boolean) => void;
  hasActiveGame?: boolean;
  isExportingProfile: boolean;
  onExport: () => void;
}

export function ExportProfileModal({
  dialogRef,
  exportSelection,
  setExportSelection,
  includePreviewBackup = false,
  onToggleIncludePreviewBackup,
  hasActiveGame = false,
  isExportingProfile,
  onExport,
}: ExportProfileModalProps) {
  const { t } = useTranslation(['settings', 'common']);

  return (
    <dialog ref={dialogRef} className="modal modal-bottom sm:modal-middle">
      <div className="modal-box max-w-md border border-base-content/10 bg-base-100 shadow-none">
        <h3 className="text-base font-medium">
          {t('settings:maintenance.backup.export_modal_title', 'Export Portable Profile')}
        </h3>
        <p className="mt-1 text-xs text-base-content/65">
          {t(
            'settings:maintenance.backup.export_modal_desc',
            'Choose which sections to include. Credentials, API keys, and Safe Mode PINs are never exported.',
          )}
        </p>
        <div className="mt-4 space-y-2 text-sm">
          {(
            [
              ['include_settings', 'Settings & preferences'],
              ['include_games', 'Configured games'],
              ['include_collections', 'Saved Collections'],
              ['include_gb_links', 'Manual GameBanana mod links'],
            ] as const
          ).map(([field, fallback]) => (
            <label key={field} className="flex cursor-pointer items-center gap-2.5">
              <input
                type="checkbox"
                className="checkbox checkbox-sm checkbox-primary"
                checked={exportSelection[field]}
                onChange={(event) =>
                  setExportSelection((prev) => ({ ...prev, [field]: event.target.checked }))
                }
              />
              <span>{t(`settings:maintenance.backup.${field}`, fallback)}</span>
            </label>
          ))}
          {onToggleIncludePreviewBackup && (
            <label
              className={`flex items-start gap-2.5 pt-1 ${
                hasActiveGame ? 'cursor-pointer' : 'cursor-not-allowed opacity-55'
              }`}
            >
              <input
                type="checkbox"
                className="checkbox checkbox-sm checkbox-primary mt-0.5"
                checked={hasActiveGame && includePreviewBackup}
                disabled={!hasActiveGame}
                onChange={(event) => onToggleIncludePreviewBackup(event.target.checked)}
              />
              <span className="leading-snug">
                <span>
                  {t(
                    'settings:maintenance.backup.include_preview_backup',
                    'Also create local preview & metadata backup zip',
                  )}
                </span>
                <span className="mt-0.5 block text-[11px] text-base-content/60">
                  {t(
                    'settings:maintenance.backup.include_preview_backup_hint',
                    'Creates a separate local preview-metadata backup zip in app data (not embedded inside .emmm-profile.json.gz).',
                  )}
                </span>
              </span>
            </label>
          )}
        </div>
        <div className="modal-action">
          <form method="dialog">
            <button className="btn btn-ghost">{t('common:action.cancel')}</button>
          </form>
          <button
            type="button"
            className="btn btn-primary gap-1.5"
            disabled={isExportingProfile}
            onClick={onExport}
          >
            <Download size={14} />
            {t('settings:maintenance.backup.export_profile_confirm', 'Save Bundle')}
          </button>
        </div>
      </div>
      <form method="dialog" className="modal-backdrop bg-overlay-mask">
        <button>{t('common:action.close')}</button>
      </form>
    </dialog>
  );
}

interface ImportProfileModalProps {
  dialogRef: RefObject<HTMLDialogElement | null>;
  importPreview: ProfileBackupPreviewDto | null;
  applyFlags: ProfileApplyFlags;
  setApplyFlags: Dispatch<SetStateAction<ProfileApplyFlags>>;
  remaps: Record<string, GamePathRemapDto>;
  setRemaps: Dispatch<SetStateAction<Record<string, GamePathRemapDto>>>;
  isImportingProfile: boolean;
  onPickRemapDir: (gameId: string, field: 'path' | 'mod_path') => void;
  onApply: () => void;
}

export function ImportProfileModal({
  dialogRef,
  importPreview,
  applyFlags,
  setApplyFlags,
  remaps,
  setRemaps,
  isImportingProfile,
  onPickRemapDir,
  onApply,
}: ImportProfileModalProps) {
  const { t } = useTranslation(['settings', 'common']);

  return (
    <dialog ref={dialogRef} className="modal modal-bottom sm:modal-middle">
      <div className="modal-box max-h-[calc(100dvh-2rem)] max-w-2xl flex flex-col border border-base-content/10 bg-base-100 shadow-none">
        <h3 className="text-base font-medium shrink-0">
          {t('settings:maintenance.backup.import_modal_title', 'Import Portable Profile')}
        </h3>
        {importPreview && (
          <div className="mt-3 min-h-0 flex-1 space-y-4 overflow-y-auto text-sm">
            <div className="rounded-lg bg-base-200/60 p-3 text-xs space-y-1">
              <p>
                {t('settings:maintenance.backup.preview_meta', {
                  version: importPreview.app_version,
                  date: importPreview.created_at_utc,
                  defaultValue: `Created ${importPreview.created_at_utc} (EMMM ${importPreview.app_version})`,
                })}
              </p>
              <p className="text-base-content/70">
                {t('settings:maintenance.backup.preview_counts', {
                  games: importPreview.games_count,
                  collections: importPreview.collections_count,
                  links: importPreview.gb_links_count,
                  defaultValue: `${importPreview.games_count} games · ${importPreview.collections_count} collections · ${importPreview.gb_links_count} GameBanana links`,
                })}
              </p>
            </div>

            <div className="space-y-2">
              {importPreview.has_settings && (
                <label className="flex cursor-pointer items-center gap-2">
                  <input
                    type="checkbox"
                    className="checkbox checkbox-sm checkbox-primary"
                    checked={applyFlags.apply_settings}
                    onChange={(e) =>
                      setApplyFlags((p) => ({ ...p, apply_settings: e.target.checked }))
                    }
                  />
                  <span>{t('settings:maintenance.backup.apply_settings', 'Apply settings')}</span>
                </label>
              )}
              {importPreview.games_count > 0 && (
                <label className="flex cursor-pointer items-center gap-2">
                  <input
                    type="checkbox"
                    className="checkbox checkbox-sm checkbox-primary"
                    checked={applyFlags.apply_games}
                    onChange={(e) =>
                      setApplyFlags((p) => ({ ...p, apply_games: e.target.checked }))
                    }
                  />
                  <span>{t('settings:maintenance.backup.apply_games', 'Import games')}</span>
                </label>
              )}
              {importPreview.collections_count > 0 && (
                <>
                  <label className="flex cursor-pointer items-center gap-2">
                    <input
                      type="checkbox"
                      className="checkbox checkbox-sm checkbox-primary"
                      checked={applyFlags.apply_collections}
                      onChange={(e) =>
                        setApplyFlags((p) => ({ ...p, apply_collections: e.target.checked }))
                      }
                    />
                    <span>
                      {t('settings:maintenance.backup.apply_collections', 'Import Collections')}
                    </span>
                  </label>
                  {applyFlags.apply_collections && (
                    <label className="ml-6 flex cursor-pointer items-center gap-2 text-xs text-warning">
                      <input
                        type="checkbox"
                        className="checkbox checkbox-xs checkbox-warning"
                        checked={applyFlags.replace_existing_collections}
                        onChange={(e) =>
                          setApplyFlags((p) => ({
                            ...p,
                            replace_existing_collections: e.target.checked,
                          }))
                        }
                      />
                      <span>
                        {t(
                          'settings:maintenance.backup.replace_collections',
                          'Overwrite existing Collections with matching IDs',
                        )}
                      </span>
                    </label>
                  )}
                </>
              )}
              {importPreview.gb_links_count > 0 && (
                <label className="flex cursor-pointer items-center gap-2">
                  <input
                    type="checkbox"
                    className="checkbox checkbox-sm checkbox-primary"
                    checked={applyFlags.apply_gb_links}
                    onChange={(e) =>
                      setApplyFlags((p) => ({ ...p, apply_gb_links: e.target.checked }))
                    }
                  />
                  <span>
                    {t('settings:maintenance.backup.apply_gb_links', 'Import GameBanana links')}
                  </span>
                </label>
              )}
            </div>

            {importPreview.unmapped_games.length > 0 && (
              <div className="space-y-3 border-t border-base-300/70 pt-3">
                <p className="text-xs font-medium text-warning">
                  {t(
                    'settings:maintenance.backup.remap_heading',
                    'Some imported paths do not exist on this PC. Remap them below or adjust later in Settings:',
                  )}
                </p>
                {importPreview.unmapped_games.map((game) => {
                  const remap = remaps[game.game_id] ?? {
                    game_id: game.game_id,
                    path: game.exported_path,
                    mod_path: game.exported_mod_path ?? '',
                  };
                  return (
                    <div
                      key={game.game_id}
                      className="space-y-2 rounded-lg border border-base-content/10 p-2.5 text-xs"
                    >
                      <p className="font-medium">{game.name}</p>
                      <div className="flex items-center gap-2">
                        <input
                          type="text"
                          className="input input-bordered input-xs flex-1 font-mono"
                          value={remap.path}
                          placeholder={game.exported_path}
                          onChange={(e) =>
                            setRemaps((prev) => ({
                              ...prev,
                              [game.game_id]: { ...remap, path: e.target.value },
                            }))
                          }
                        />
                        <button
                          type="button"
                          className="btn btn-xs btn-neutral"
                          onClick={() => onPickRemapDir(game.game_id, 'path')}
                        >
                          {t('games.form.browse', 'Browse')}
                        </button>
                      </div>
                      <div className="flex items-center gap-2">
                        <input
                          type="text"
                          className="input input-bordered input-xs flex-1 font-mono"
                          value={remap.mod_path}
                          placeholder={game.exported_mod_path ?? 'Mods folder'}
                          onChange={(e) =>
                            setRemaps((prev) => ({
                              ...prev,
                              [game.game_id]: { ...remap, mod_path: e.target.value },
                            }))
                          }
                        />
                        <button
                          type="button"
                          className="btn btn-xs btn-neutral"
                          onClick={() => onPickRemapDir(game.game_id, 'mod_path')}
                        >
                          {t('games.form.browse', 'Browse')}
                        </button>
                      </div>
                    </div>
                  );
                })}
              </div>
            )}
          </div>
        )}
        <div className="modal-action shrink-0">
          <form method="dialog">
            <button className="btn btn-ghost">{t('common:action.cancel')}</button>
          </form>
          <button
            type="button"
            className="btn btn-primary"
            disabled={isImportingProfile}
            onClick={onApply}
          >
            {isImportingProfile
              ? t('common:status.loading')
              : t('settings:maintenance.backup.import_confirm', 'Import Selected')}
          </button>
        </div>
      </div>
      <form method="dialog" className="modal-backdrop bg-overlay-mask">
        <button>{t('common:action.close')}</button>
      </form>
    </dialog>
  );
}
