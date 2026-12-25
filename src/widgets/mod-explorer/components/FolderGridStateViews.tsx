import { useTranslation } from 'react-i18next';
import type { ViewMode } from '@/entities/mod';
import ListStateView from '../../../shared/ui/components/ui/ListStateView';
import WorkspacePanelSkeleton from '../../../shared/ui/components/ui/WorkspacePanelSkeleton';
import FolderGridEmpty from './FolderGridEmpty';

interface FolderGridStateViewsProps {
  isLoading: boolean;
  isError: boolean;
  error: unknown;
  visibleCount: number;
  isFlatModRoot: boolean;
  viewMode?: ViewMode;
  isMobile?: boolean;
  explorerSearchQuery: string;
  hasClientFilter?: boolean;
  onClearClientFilters?: () => void;
  currentPath: string[];
  setExplorerSearch: (query: string) => void;
  handleBreadcrumbClick: (index: number) => void;
  handleImportFiles: (paths: string[]) => void | Promise<void>;
}

export default function FolderGridStateViews({
  isLoading,
  isError,
  error,
  visibleCount,
  isFlatModRoot,
  viewMode = 'grid',
  isMobile = false,
  explorerSearchQuery,
  hasClientFilter,
  onClearClientFilters,
  currentPath,
  setExplorerSearch,
  handleBreadcrumbClick,
  handleImportFiles,
}: FolderGridStateViewsProps) {
  const { t } = useTranslation(['grid']);
  const skeletonVariant =
    viewMode === 'list' || isMobile ? 'folder-list' : viewMode === 'cards3d' ? 'grid-3d' : 'grid';

  return (
    <ListStateView
      isLoading={isLoading}
      isError={isError}
      error={error}
      errorFallback={t('status.load_error')}
      loadingContent={<WorkspacePanelSkeleton variant={skeletonVariant} />}
    >
      {visibleCount > 0 ? null : isFlatModRoot ? (
        <div className="flex-1 flex flex-col items-center justify-center gap-2 p-6 text-base-content/40">
          <p className="text-sm font-medium">{t('status.no_subfolders')}</p>
          <p className="text-xs text-center">{t('status.preview_hint')}</p>
        </div>
      ) : (
        <FolderGridEmpty
          explorerSearchQuery={explorerSearchQuery}
          hasClientFilter={hasClientFilter}
          onClearClientFilters={onClearClientFilters}
          currentPath={currentPath}
          setExplorerSearch={setExplorerSearch}
          handleBreadcrumbClick={handleBreadcrumbClick}
          handleImportFiles={(paths) => {
            void handleImportFiles(paths);
          }}
        />
      )}
    </ListStateView>
  );
}
