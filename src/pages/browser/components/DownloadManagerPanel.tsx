import { useEffect, useMemo, useState } from 'react';
import { FileArchive } from 'lucide-react';
import { commands } from '@/shared/api/tauri/bindings';
import { toast } from '@/shared/ui/toast';
import { DOWNLOAD_STATUS_BADGE } from '../downloadStatusBadge';
import {
  buildQueuePositionMap,
  getDownloadFailureMessageKey,
  getDownloadProgress,
  isClearableDownloadItem,
  isDownloadFileMissing,
  resolveDownloadThumbnailSrc,
} from '../downloadPresentation';
import {
  extractDownloadDomain,
  formatDownloadTimestamp,
  formatRemainingEta,
  getDownloadSpeedBps,
} from '@/entities/browser';
import { useShallow } from 'zustand/react/shallow';
import { useBrowserStore } from '@/entities/browser';
import { useAppStore } from '@/app/store';
import { useDownloads } from '../hooks/useDownloads';
import { useTranslation } from 'react-i18next';
import type { BrowserDownloadItem } from '../types';
import { formatBytes } from '@/shared/lib/utils/formatters';
import WorkspacePanelSkeleton from '@/shared/ui/components/ui/WorkspacePanelSkeleton';
import { DownloadsSidebar } from '@/shared/ui/components/downloads/DownloadsSidebar';
import type { BrowserSidePanelLayout } from '../browserSurfacePresentation';
import { DownloadTransferActions } from './DownloadTransferActions';

interface DownloadManagerPanelProps {
  layout: BrowserSidePanelLayout;
}

export function DownloadManagerPanel({ layout }: DownloadManagerPanelProps) {
  const { t } = useTranslation(['browser']);
  const activeGameId = useAppStore((state) => state.activeGameId);
  const { closeDownloadPanel } = useBrowserStore(
    useShallow((state) => ({
      closeDownloadPanel: state.closeDownloadPanel,
    })),
  );

  const {
    downloads,
    deleteDownload,
    cancelDownload,
    pauseDownload,
    resumeDownload,
    openDownloadFile,
    openDownloadLocation,
    clearFinishedDownloads,
    isClearingFinished,
    retryDownload,
    refreshDownloads,
    isLoading,
    isRefreshing,
  } = useDownloads(activeGameId, { subscribe: false, refetchOnWindowFocus: true });
  const queuePositionById = useMemo(() => buildQueuePositionMap(downloads), [downloads]);
  const hasClearable = useMemo(
    () => downloads.some((item) => isClearableDownloadItem(item)),
    [downloads],
  );
  const [isSuspended, setIsSuspended] = useState(false);
  const [isTogglingSuspend, setIsTogglingSuspend] = useState(false);
  useEffect(() => {
    let active = true;
    void commands
      .browserGetDownloadsSuspended()
      .then((value) => {
        if (active) setIsSuspended(value);
      })
      .catch(() => undefined);
    return () => {
      active = false;
    };
  }, []);
  const handleToggleSuspendAll = async () => {
    setIsTogglingSuspend(true);
    try {
      setIsSuspended(await commands.browserSetDownloadsSuspended(!isSuspended));
    } catch {
      toast.error(t('downloads.feedback.suspend_failed'));
    } finally {
      setIsTogglingSuspend(false);
    }
  };

  const numericQueuePositions = useMemo(() => {
    const map = new Map<string, number>();
    queuePositionById.forEach((value, key) => {
      if (typeof value === 'number') map.set(key, value);
    });
    return map;
  }, [queuePositionById]);

  return (
    <DownloadsSidebar
      open
      layout={layout === 'docked' ? 'docked' : 'sheet'}
      downloads={downloads}
      queuePositionById={numericQueuePositions}
      title={t('downloads.title')}
      emptyLabel={t('downloads.empty')}
      openFullLabel={t('downloads.view_detail')}
      clearLabel={t('downloads.clear_history')}
      loadingSlot={<WorkspacePanelSkeleton variant="list" />}
      isLoading={isLoading}
      isRefreshing={isRefreshing}
      isSuspended={isSuspended}
      isTogglingSuspend={isTogglingSuspend}
      clearPending={isClearingFinished}
      onPause={(id) => pauseDownload(id)}
      onResume={(id) => resumeDownload(id)}
      onCancel={(id) => cancelDownload(id)}
      onRetry={(id) => retryDownload(id)}
      onRemove={(id) => deleteDownload({ id, deleteFile: false })}
      onOpenFile={(id) => openDownloadFile(id)}
      onOpenLocation={(id) => openDownloadLocation(id)}
      onToggleSuspendAll={() => void handleToggleSuspendAll()}
      onRefresh={() => void refreshDownloads()}
      onClearFinished={hasClearable ? () => clearFinishedDownloads(downloads) : undefined}
      onOpenFullDownloads={() => {
        useAppStore.getState().setWorkspaceView('downloads');
        closeDownloadPanel();
      }}
      onOpenModInbox={() => {
        useAppStore.getState().setWorkspaceView('mod-inbox');
        closeDownloadPanel();
      }}
      onClose={closeDownloadPanel}
    />
  );
}

interface RowProps {
  item: BrowserDownloadItem;
  queuePosition: number | null;
  variant?: 'compact' | 'full';
  onRemoveFromList: () => void;
  onDeleteFile: () => void;
  onRename: (filename: string) => Promise<unknown>;
  onOpenFile: () => void;
  onOpenLocation: () => void;
  onCancel: () => void;
  onPause: () => void;
  onResume: () => void;
  onMoveToTop?: () => void;
  onRefreshLink: () => void;
  onOpenSource: () => void;
  onRetry: () => void;
  onOpenModInbox?: () => void;
}

function DownloadThumbnail({ path }: { path: string }) {
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    setFailed(false);
  }, [path]);

  if (failed) {
    return (
      <span
        aria-hidden="true"
        className="flex h-10 w-10 shrink-0 items-center justify-center rounded-lg border border-base-300 bg-base-200 text-base-content/50"
      >
        <FileArchive size={16} />
      </span>
    );
  }

  return (
    <img
      src={resolveDownloadThumbnailSrc(path)}
      alt=""
      loading="lazy"
      onError={() => setFailed(true)}
      className="h-10 w-10 shrink-0 rounded-lg border border-base-300 bg-base-200 object-cover"
    />
  );
}

export function DownloadRow({
  item,
  queuePosition,
  variant = 'compact',
  onRemoveFromList,
  onDeleteFile,
  onRename,
  onOpenFile,
  onOpenLocation,
  onCancel,
  onPause,
  onResume,
  onMoveToTop,
  onRefreshLink,
  onOpenSource,
  onRetry,
  onOpenModInbox,
}: RowProps) {
  const { t } = useTranslation(['browser']);
  const fileMissing = isDownloadFileMissing(item);
  const badge = fileMissing
    ? {
        labelKey: 'downloads.status.missing',
        cls: 'badge-warning',
        icon: DOWNLOAD_STATUS_BADGE.failed.icon,
        spin: false,
      }
    : (DOWNLOAD_STATUS_BADGE[item.status] ?? DOWNLOAD_STATUS_BADGE.requested);
  const BadgeIcon = badge.icon;
  const progress = getDownloadProgress(item);
  const speedBps = item.status === 'in_progress' ? getDownloadSpeedBps(item.id) : 0;
  const remainingEta =
    item.status === 'in_progress' && item.bytes_total && item.bytes_total > item.bytes_received
      ? formatRemainingEta(item.bytes_total - item.bytes_received, speedBps)
      : null;
  const domain = extractDownloadDomain(item.source_url);
  const timestamp = formatDownloadTimestamp(item.finished_at ?? item.started_at);
  const metaParts = [domain, timestamp].filter(Boolean) as string[];
  const compactMetaTooltip = [item.filename, ...metaParts, item.category_name]
    .filter(Boolean)
    .join(' · ');

  return (
    <div className="flex items-start gap-3 px-4 py-3 border-b border-base-300/50 last:border-b-0 hover:bg-base-300/30 transition-colors">
      {item.thumbnail_path && <DownloadThumbnail path={item.thumbnail_path} />}
      <div className="flex-1 min-w-0">
        <div className="flex flex-wrap items-center gap-2">
          <p
            className={`text-sm font-medium text-base-content truncate ${
              variant === 'full' ? 'max-w-md' : 'max-w-50'
            }`}
            title={variant === 'compact' ? compactMetaTooltip : item.filename}
          >
            {item.filename}
          </p>
          <span className={`badge badge-sm ${badge.cls} gap-1`}>
            {BadgeIcon && (
              <BadgeIcon size={11} className={badge.spin ? 'animate-spin' : undefined} />
            )}
            {t(badge.labelKey)}
          </span>
          {variant === 'full' && item.category_name && (
            <span className="badge badge-xs badge-ghost">{item.category_name}</span>
          )}
        </div>

        {variant === 'full' && metaParts.length > 0 && (
          <p className="mt-0.5 truncate text-[11px] text-base-content/50">
            {metaParts.join(' · ')}
          </p>
        )}

        {item.status === 'requested' && queuePosition !== null && (
          <p className="text-xs text-base-content/55 mt-1">
            {t('downloads.queue_position', { position: queuePosition })}
          </p>
        )}

        {item.status === 'in_progress' && (
          <div className="mt-1.5">
            <progress
              className="progress progress-primary w-full h-1.5"
              {...(progress === null ? {} : { value: progress, max: 100 })}
            />
            <div className="mt-0.5 flex flex-wrap items-center justify-between gap-2 text-xs text-base-content/60 tabular-nums">
              <span>
                {t('downloads.progress_received', {
                  received: formatBytes(item.bytes_received),
                  total: item.bytes_total
                    ? formatBytes(item.bytes_total)
                    : t('downloads.unknown_size'),
                })}
                {speedBps > 0 && ` · ${t('downloads.speed_rate', { rate: formatBytes(speedBps) })}`}
                {remainingEta && ` · ${t('downloads.eta', { time: remainingEta })}`}
              </span>
              {progress !== null && <span>{progress}%</span>}
            </div>
          </div>
        )}

        {item.status !== 'in_progress' &&
          item.status !== 'requested' &&
          variant === 'full' &&
          Boolean(item.bytes_total || item.bytes_received) && (
            <p className="mt-1 text-xs text-base-content/55 tabular-nums">
              {formatBytes(item.bytes_total ?? item.bytes_received)}
            </p>
          )}

        {item.status === 'paused' && item.bytes_received > 0 && (
          <p className="mt-1 text-xs text-base-content/55 tabular-nums">
            {t('downloads.progress_received', {
              received: formatBytes(item.bytes_received),
              total: item.bytes_total ? formatBytes(item.bytes_total) : t('downloads.unknown_size'),
            })}
          </p>
        )}

        {item.status === 'failed' && (
          <p className="mt-1 text-xs text-error">
            {t(getDownloadFailureMessageKey(item.error_msg))}
          </p>
        )}

        {fileMissing && (
          <p className="mt-1 text-xs text-warning">{t('downloads.file_missing_hint')}</p>
        )}
      </div>

      <DownloadTransferActions
        item={item}
        variant={variant}
        queuePosition={queuePosition}
        onRemoveFromList={onRemoveFromList}
        onDeleteFile={onDeleteFile}
        onRename={onRename}
        onOpenFile={onOpenFile}
        onOpenLocation={onOpenLocation}
        onCancel={onCancel}
        onPause={onPause}
        onResume={onResume}
        onMoveToTop={onMoveToTop}
        onRefreshLink={onRefreshLink}
        onOpenSource={onOpenSource}
        onRetry={onRetry}
        onOpenModInbox={onOpenModInbox}
      />
    </div>
  );
}
