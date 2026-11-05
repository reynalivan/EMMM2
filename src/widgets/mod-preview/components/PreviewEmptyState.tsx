import { FileArchive, FolderOpen, FolderPlus } from 'lucide-react';
import { useTranslation } from 'react-i18next';

interface PreviewEmptyStateProps {
  sourceUnavailableMessage: string | null;
  onImportArchives: () => void;
  onImportFolders: () => void;
}

export default function PreviewEmptyState({
  sourceUnavailableMessage,
  onImportArchives,
  onImportFolders,
}: PreviewEmptyStateProps) {
  const { t } = useTranslation(['preview']);
  const mutationsDisabled = Boolean(sourceUnavailableMessage);

  return (
    <div className="flex h-full w-full max-w-none flex-col items-center justify-center border-l border-base-content/8 bg-base-100 p-6 pt-[var(--workspace-panel-content-inset)] text-center">
      <div className="mb-5 text-base-content/70">
        {sourceUnavailableMessage && (
          <div className="mb-4 rounded border border-warning/30 bg-warning/10 px-3 py-2 text-xs text-warning">
            {sourceUnavailableMessage}
          </div>
        )}
        <FolderOpen size={26} className="mx-auto mb-3 text-base-content/55" />
        <p className="mb-1 text-base font-medium text-base-content">
          {t('preview:empty.no_mod_selected')}
        </p>
        <p className="text-sm text-base-content/70">{t('preview:empty.select_folder')}</p>
      </div>
      <div className="flex w-full max-w-xs flex-col gap-2">
        <button
          className="btn btn-primary btn-sm gap-2"
          disabled={mutationsDisabled}
          onClick={onImportArchives}
        >
          <FileArchive size={18} />
          {t('preview:actions.import_archives')}
        </button>
        <button
          className="btn btn-outline btn-sm gap-2"
          disabled={mutationsDisabled}
          onClick={onImportFolders}
        >
          <FolderPlus size={18} />
          {t('preview:actions.import_folders')}
        </button>
      </div>
    </div>
  );
}
