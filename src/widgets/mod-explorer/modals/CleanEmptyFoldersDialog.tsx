import { useState } from 'react';
import { LoaderCircle } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { EmptyModFolderEntry } from '@/shared/api/tauri/bindings.gen';
import { AppModal } from '@/shared/ui/components/ui/AppModal';

export interface CleanEmptyFoldersDialogProps {
  open: boolean;
  entries: EmptyModFolderEntry[];
  isCleaning: boolean;
  onClose: () => void;
  onConfirm: (selectedPaths: string[]) => void;
}

export function CleanEmptyFoldersDialog({
  open,
  entries,
  isCleaning,
  onClose,
  onConfirm,
}: CleanEmptyFoldersDialogProps) {
  const { t } = useTranslation(['settings', 'common']);
  const [selectedPaths, setSelectedPaths] = useState<Set<string>>(
    () => new Set(entries.map((entry) => entry.path)),
  );

  const togglePath = (path: string) => {
    setSelectedPaths((prev) => {
      const next = new Set(prev);
      if (next.has(path)) {
        next.delete(path);
      } else {
        next.add(path);
      }
      return next;
    });
  };

  if (!open) return null;

  return (
    <AppModal
      open={open}
      onClose={isCleaning ? () => undefined : onClose}
      title={t('settings:maintenance.clean_empty_modal_title', 'Clean Empty Folders')}
      size="default"
    >
      <div className="space-y-3">
        <p className="text-sm text-base-content/75">
          {t('settings:maintenance.clean_empty_modal_body', {
            count: selectedPaths.size,
            defaultValue: `${selectedPaths.size} empty folder(s) selected to remove.`,
          })}
        </p>

        <div className="max-h-72 space-y-1.5 overflow-y-auto rounded-lg border border-base-300/60 bg-base-200/30 p-2">
          {entries.map((entry) => {
            const checked = selectedPaths.has(entry.path);
            return (
              <label
                key={entry.path}
                className="flex cursor-pointer items-start gap-2.5 rounded-md p-2 hover:bg-base-200/70"
              >
                <input
                  type="checkbox"
                  className="checkbox checkbox-primary checkbox-sm mt-0.5 shrink-0"
                  checked={checked}
                  onChange={() => togglePath(entry.path)}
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

        <div className="flex justify-end gap-2">
          <button
            type="button"
            className="btn btn-ghost btn-sm"
            disabled={isCleaning}
            onClick={onClose}
          >
            {t('common:action.cancel', 'Cancel')}
          </button>
          <button
            type="button"
            className="btn btn-warning btn-sm gap-1.5"
            disabled={isCleaning || selectedPaths.size === 0}
            onClick={() => onConfirm([...selectedPaths])}
          >
            {isCleaning && <LoaderCircle size={13} className="animate-spin" aria-hidden="true" />}
            {t('settings:maintenance.clean_empty_confirm', 'Remove Selected')}
          </button>
        </div>
      </div>
    </AppModal>
  );
}
