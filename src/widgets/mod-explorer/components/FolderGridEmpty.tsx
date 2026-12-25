import { FolderOpen, ChevronLeft, Upload, FolderInput } from 'lucide-react';
import { open } from '@tauri-apps/plugin-dialog';
import { useTranslation } from 'react-i18next';
import { formatAppError } from '@/shared/lib/appError';
import { toast } from '@/shared/ui/toast';

export interface FolderGridEmptyProps {
  explorerSearchQuery: string;
  hasClientFilter?: boolean;
  onClearClientFilters?: () => void;
  currentPath: string[];
  setExplorerSearch: (query: string) => void;
  handleBreadcrumbClick: (index: number) => void;
  handleImportFiles: (paths: string[]) => void;
}

export default function FolderGridEmpty({
  explorerSearchQuery,
  hasClientFilter = false,
  onClearClientFilters,
  currentPath,
  setExplorerSearch,
  handleBreadcrumbClick,
  handleImportFiles,
}: FolderGridEmptyProps) {
  const { t } = useTranslation(['grid']);

  return (
    <div className="flex flex-1 flex-col items-center justify-center gap-3 p-6">
      <FolderOpen size={24} className="text-base-content/50" />
      <p className="text-center text-sm text-base-content/70">
        {explorerSearchQuery
          ? t('empty.no_match')
          : hasClientFilter
            ? t('empty.no_filter_match')
            : currentPath.length > 0
              ? t('empty.folder_empty')
              : t('empty.no_mods')}
      </p>

      {explorerSearchQuery && (
        <button
          className="btn btn-sm btn-ghost mt-1 gap-2 text-primary"
          onClick={() => setExplorerSearch('')}
        >
          {t('empty.clear_search')}
        </button>
      )}

      {!explorerSearchQuery && hasClientFilter && onClearClientFilters && (
        <button
          type="button"
          className="btn btn-sm btn-ghost mt-1 gap-2 text-primary"
          onClick={onClearClientFilters}
        >
          {t('empty.clear_filters')}
        </button>
      )}

      {/* When navigated into an empty folder → show back + import suggestion */}
      {!explorerSearchQuery && !hasClientFilter && currentPath.length > 0 && (
        <div className="mt-1 flex flex-col items-center gap-3">
          <button
            className="btn btn-ghost btn-sm gap-2 text-base-content/60"
            onClick={() => handleBreadcrumbClick(currentPath.length - 2)}
          >
            <ChevronLeft size={16} />
            {t('empty.go_back')}
          </button>

          <p className="text-sm text-base-content/65">{t('empty.import_hint')}</p>
          <div className="flex gap-2">
            <button
              className="btn btn-soft btn-sm gap-2"
              onClick={async () => {
                try {
                  const selected = await open({
                    multiple: true,
                    filters: [{ name: 'Archives', extensions: ['zip', 'rar', '7z'] }],
                  });
                  if (selected) {
                    const paths = Array.isArray(selected) ? selected : [selected];
                    handleImportFiles(paths);
                  }
                } catch (error) {
                  toast.error(formatAppError(error));
                }
              }}
            >
              <Upload size={14} />
              {t('empty.import_archive')}
            </button>
            <button
              className="btn btn-soft btn-sm gap-2"
              onClick={async () => {
                try {
                  const selected = await open({ directory: true, multiple: false });
                  if (selected) {
                    const paths = Array.isArray(selected) ? selected : [selected];
                    handleImportFiles(paths);
                  }
                } catch (error) {
                  toast.error(formatAppError(error));
                }
              }}
            >
              <FolderInput size={14} />
              {t('empty.import_folder')}
            </button>
          </div>
        </div>
      )}
    </div>
  );
}
