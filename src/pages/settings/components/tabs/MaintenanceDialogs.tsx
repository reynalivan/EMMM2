import type { RefObject } from 'react';
import { useTranslation } from 'react-i18next';
import type { EmptyModFolderEntry } from '../../../../shared/api/tauri/bindings.gen';

interface MaintenanceDialogsProps {
  disableAllModalRef?: RefObject<HTMLDialogElement | null>;
  cleanEmptyModalRef: RefObject<HTMLDialogElement | null>;
  resetModalRef: RefObject<HTMLDialogElement | null>;
  activeGameLabel: string;
  isProcessing: boolean;
  emptyFolders: EmptyModFolderEntry[];
  selectedEmptyPaths: Set<string>;
  backupBeforeDisable?: boolean;
  onToggleBackupBeforeDisable?: (checked: boolean) => void;
  onToggleEmptyFolder: (path: string) => void;
  onConfirmDisableAll?: () => void;
  onConfirmCleanEmpty: () => void;
  onConfirmResetDatabase: () => void;
}

export function MaintenanceDialogs({
  disableAllModalRef,
  cleanEmptyModalRef,
  resetModalRef,
  activeGameLabel,
  isProcessing,
  emptyFolders,
  selectedEmptyPaths,
  backupBeforeDisable = true,
  onToggleBackupBeforeDisable,
  onToggleEmptyFolder,
  onConfirmDisableAll,
  onConfirmCleanEmpty,
  onConfirmResetDatabase,
}: MaintenanceDialogsProps) {
  const { t } = useTranslation(['settings', 'common']);

  return (
    <>
      {disableAllModalRef && (
        <dialog ref={disableAllModalRef} className="modal modal-bottom sm:modal-middle">
          <div className="modal-box max-w-lg border border-base-content/10 bg-base-100 shadow-none">
            <h3 className="text-base font-medium">
              {t('settings:maintenance.disable_all_modal_title')}
            </h3>
            <p className="py-4 text-sm text-base-content/80">
              {t('settings:maintenance.disable_all_modal_body', {
                game: activeGameLabel,
              })}
            </p>
            {onToggleBackupBeforeDisable && (
              <label className="mb-2 flex cursor-pointer items-center gap-2.5 rounded-lg border border-base-content/10 bg-base-200/40 px-3 py-2.5 text-xs">
                <input
                  type="checkbox"
                  className="checkbox checkbox-primary checkbox-xs"
                  checked={backupBeforeDisable}
                  onChange={(event) => onToggleBackupBeforeDisable(event.target.checked)}
                />
                <span className="text-base-content/85">
                  {t(
                    'settings:maintenance.disable_all_backup_option',
                    'Back up current active mods as a collection before disabling',
                  )}
                </span>
              </label>
            )}
            <div className="modal-action">
              <form method="dialog">
                <button className="btn btn-ghost">{t('common:action.cancel')}</button>
              </form>
              <button
                className="btn btn-warning"
                onClick={onConfirmDisableAll}
                disabled={isProcessing}
              >
                {t('settings:maintenance.disable_all_confirm')}
              </button>
            </div>
          </div>
          <form method="dialog" className="modal-backdrop bg-overlay-mask">
            <button>{t('common:action.close')}</button>
          </form>
        </dialog>
      )}

      <dialog ref={cleanEmptyModalRef} className="modal modal-bottom sm:modal-middle">
        <div className="modal-box flex max-h-[calc(100dvh-1.5rem)] max-w-xl flex-col border border-base-content/10 bg-base-100 shadow-none">
          <h3 className="shrink-0 text-base font-medium">
            {t('settings:maintenance.clean_empty_modal_title')}
          </h3>
          <p className="shrink-0 py-2 text-sm text-base-content/75">
            {t('settings:maintenance.clean_empty_modal_body', {
              count: selectedEmptyPaths.size,
            })}
          </p>
          <div className="my-2 min-h-0 flex-1 space-y-1.5 overflow-y-auto rounded-lg border border-base-300/60 bg-base-200/30 p-2">
            {emptyFolders.map((entry) => {
              const checked = selectedEmptyPaths.has(entry.path);
              return (
                <label
                  key={entry.path}
                  className="flex cursor-pointer items-start gap-2.5 rounded-md p-2 hover:bg-base-200/70"
                >
                  <input
                    type="checkbox"
                    className="checkbox checkbox-primary checkbox-sm mt-0.5 shrink-0"
                    checked={checked}
                    onChange={() => onToggleEmptyFolder(entry.path)}
                  />
                  <div className="min-w-0 flex-1">
                    <div className="truncate text-sm font-medium" title={entry.relative_path}>
                      {entry.relative_path}
                    </div>
                    {entry.sidecar_files.length > 0 && (
                      <div className="truncate text-xs text-base-content/55">
                        {t('settings:maintenance.clean_empty_sidecars', {
                          files: entry.sidecar_files.join(', '),
                        })}
                      </div>
                    )}
                  </div>
                </label>
              );
            })}
          </div>
          <div className="modal-action shrink-0">
            <form method="dialog">
              <button className="btn btn-ghost">{t('common:action.cancel')}</button>
            </form>
            <button
              className="btn btn-error"
              onClick={onConfirmCleanEmpty}
              disabled={isProcessing || selectedEmptyPaths.size === 0}
            >
              {t('settings:maintenance.clean_empty_confirm', {
                count: selectedEmptyPaths.size,
              })}
            </button>
          </div>
        </div>
        <form method="dialog" className="modal-backdrop bg-overlay-mask">
          <button>{t('common:action.close')}</button>
        </form>
      </dialog>

      <dialog ref={resetModalRef} className="modal modal-bottom sm:modal-middle">
        <div className="modal-box max-w-lg border border-base-content/10 bg-base-100 shadow-none">
          <h3 className="text-base font-medium">{t('settings:maintenance.modal_title')}</h3>
          <p className="py-4">{t('settings:maintenance.modal_body')}</p>
          <p className="text-sm text-info">{t('settings:maintenance.danger_info')}</p>
          <p className="mt-2 text-sm font-semibold text-error">
            {t('settings:maintenance.modal_error')}
          </p>
          <div className="modal-action">
            <form method="dialog">
              <button className="btn btn-ghost">{t('common:action.cancel')}</button>
            </form>
            <button
              id="btn-confirm-reset"
              className="btn btn-error"
              onClick={onConfirmResetDatabase}
            >
              {t('settings:maintenance.confirm_reset')}
            </button>
          </div>
        </div>
        <form method="dialog" className="modal-backdrop bg-overlay-mask">
          <button>{t('common:action.close')}</button>
        </form>
      </dialog>
    </>
  );
}
