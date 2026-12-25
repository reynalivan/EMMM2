import { useMemo, useState } from 'react';
import {
  type DownloadListFilter,
  buildQueuePositionMap,
  filterDownloads,
  isClearableDownloadItem,
} from '../downloadPresentation';
import { useDownloads } from '../hooks/useDownloads';
import { Download, RefreshCw, Trash2 } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useAppStore } from '@/app/store';
import { useSettings } from '@/entities/settings';
import {
  WorkspaceContextBar,
  WorkspacePageContent,
  WorkspacePageFrame,
} from '@/shared/ui/components/layout/WorkspacePageFrame';
import { TopBarActionsPortal } from '@/widgets/top-bar';
import { DownloadList } from './DownloadList';
import { DownloadsSummaryStrip } from './DownloadsSummaryStrip';
import WorkspacePanelSkeleton from '@/shared/ui/components/ui/WorkspacePanelSkeleton';

export default function DownloadsPage() {
  const { t } = useTranslation('browser');
  const setWorkspaceView = useAppStore((state) => state.setWorkspaceView);
  const activeGameId = useAppStore((state) => state.activeGameId);
  const {
    downloads,
    deleteDownload,
    cancelDownload,
    pauseDownload,
    resumeDownload,
    reorderQueuedDownload,
    refreshDownloadLink,
    openDownloadSource,
    renameDownload,
    openDownloadFile,
    openDownloadLocation,
    clearFinishedDownloads,
    isClearingFinished,
    retryDownload,
    refreshDownloads,
    isLoading,
    isRefreshing,
  } = useDownloads(activeGameId, { subscribe: false, refetchOnWindowFocus: true });
  const [filter, setFilter] = useState<DownloadListFilter>('all');
  const { settings } = useSettings();
  const [bandwidthOverride, setBandwidthOverride] = useState<number | null>(null);
  const bandwidthLimitBps = bandwidthOverride ?? settings?.download_bandwidth_limit_bps ?? 0;
  const queuePositionById = useMemo(() => buildQueuePositionMap(downloads), [downloads]);
  const visibleDownloads = useMemo(() => filterDownloads(downloads, filter), [downloads, filter]);
  const clearableCount = useMemo(
    () => downloads.filter((item) => isClearableDownloadItem(item)).length,
    [downloads],
  );

  return (
    <WorkspacePageFrame context={<WorkspaceContextBar description={t('downloads.description')} />}>
      <TopBarActionsPortal>
        <button
          className="btn btn-ghost btn-sm btn-square"
          onClick={() => void refreshDownloads()}
          disabled={isRefreshing}
          title={t('downloads.refresh')}
          aria-label={t('downloads.refresh')}
        >
          <RefreshCw size={16} className={isRefreshing ? 'animate-spin' : undefined} />
        </button>
      </TopBarActionsPortal>
      <WorkspacePageContent className="space-y-4">
        {isLoading ? (
          <WorkspacePanelSkeleton variant="list" />
        ) : downloads.length === 0 ? (
          <div className="flex flex-col items-center justify-center py-20 text-center text-base-content/70">
            <Download size={48} className="mb-4 text-base-content/30" />
            <h2 className="text-lg font-semibold text-base-content">{t('downloads.empty')}</h2>
          </div>
        ) : (
          <>
            <DownloadsSummaryStrip
              downloads={downloads}
              bandwidthLimitBps={bandwidthLimitBps}
              onBandwidthLimitChange={setBandwidthOverride}
            />
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex flex-wrap items-center gap-1" role="tablist">
                {(['all', 'active', 'ready', 'history'] as const).map((tab) => (
                  <button
                    key={tab}
                    type="button"
                    role="tab"
                    aria-selected={filter === tab}
                    className={`btn btn-sm ${
                      filter === tab ? 'btn-primary' : 'btn-ghost text-base-content/70'
                    }`}
                    onClick={() => setFilter(tab)}
                  >
                    {t(`downloads.filter.${tab}`)}
                  </button>
                ))}
              </div>
              {clearableCount > 0 && clearFinishedDownloads && (
                <button
                  type="button"
                  className="btn btn-ghost btn-sm gap-1.5 text-base-content/70"
                  disabled={isClearingFinished}
                  onClick={() => clearFinishedDownloads(downloads)}
                >
                  <Trash2 size={14} />
                  {t('downloads.clear_history')}
                </button>
              )}
            </div>
            {visibleDownloads.length === 0 ? (
              <div className="workspace-surface py-12 text-center text-sm text-base-content/60">
                {t('downloads.empty')}
              </div>
            ) : (
              <DownloadList
                items={visibleDownloads}
                queuePositionById={queuePositionById}
                variant="full"
                virtualizedClassName="workspace-surface flex min-h-0 max-h-[calc(100vh-22rem)] flex-col overflow-hidden"
                plainClassName="workspace-surface overflow-hidden"
                onRemoveFromList={(id) => deleteDownload({ id, deleteFile: false })}
                onDeleteFile={(id) => deleteDownload({ id, deleteFile: true })}
                onRename={(id, filename) => renameDownload({ id, filename })}
                onOpenFile={(id) => openDownloadFile(id)}
                onOpenLocation={(id) => openDownloadLocation(id)}
                onCancel={(id) => cancelDownload(id)}
                onPause={(id) => pauseDownload(id)}
                onResume={(id) => resumeDownload(id)}
                onMoveToTop={
                  reorderQueuedDownload
                    ? (id) => reorderQueuedDownload({ id, beforeId: null })
                    : undefined
                }
                onRefreshLink={(id) => refreshDownloadLink(id)}
                onOpenSource={(id) => openDownloadSource(id)}
                onRetry={(id) => retryDownload(id)}
                onOpenModInbox={() => setWorkspaceView('mod-inbox')}
              />
            )}
          </>
        )}
      </WorkspacePageContent>
    </WorkspacePageFrame>
  );
}
