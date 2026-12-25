import { useEffect, useMemo, useState, type ReactNode, type RefObject } from 'react';
import { convertFileSrc } from '@tauri-apps/api/core';
import { useTranslation } from 'react-i18next';
import {
  AlertCircle,
  ArrowUpRight,
  CheckCircle2,
  Download,
  FileArchive,
  FolderOpen,
  Inbox,
  Loader2,
  Pause,
  Play,
  RefreshCw,
  RotateCw,
  Trash2,
  X,
} from 'lucide-react';
import { formatBytes } from '@/shared/lib/utils/formatters';

export interface DownloadsSidebarDownloadItem {
  id: string;
  filename: string;
  status: string;
  bytes_received: number;
  bytes_total?: number | null;
  queue_order?: number;
  can_resume?: boolean | null;
  error_msg?: string | null;
  thumbnail_path?: string | null;
  gamebanana_item_id?: number | null;
}

export interface DownloadsSidebarTrackedItem {
  phase?: string;
  modName?: string;
  action?: string;
  error?: string | null;
}

export interface DownloadsSidebarProps {
  open?: boolean;
  layout?: 'drawer' | 'docked' | 'sheet';
  downloads: DownloadsSidebarDownloadItem[];
  trackedInstalls?: Record<string, DownloadsSidebarTrackedItem>;
  queuePositionById: ReadonlyMap<string, number>;
  title?: string;
  emptyLabel?: string;
  openFullLabel?: string;
  clearLabel?: string;
  loadingSlot?: ReactNode;
  isLoading?: boolean;
  isRefreshing?: boolean;
  isSuspended?: boolean;
  isTogglingSuspend?: boolean;
  pausePending?: boolean;
  resumePending?: boolean;
  cancelPending?: boolean;
  retryPending?: boolean;
  clearPending?: boolean;
  returnFocusRef?: RefObject<HTMLButtonElement | null>;
  onPause: (id: string) => void;
  onResume: (id: string) => void;
  onCancel: (id: string) => void;
  onRetry?: (id: string) => void;
  onRemove?: (id: string) => void;
  onOpenFile?: (id: string) => void;
  onOpenLocation?: (id: string) => void;
  onToggleSuspendAll?: () => void;
  onRefresh?: () => void;
  onClearFinished?: (ids: string[]) => void;
  onSelectModId?: (modId: number) => void;
  onOpenFullDownloads: () => void;
  onOpenModInbox: () => void;
  onClose: () => void;
}

function SidebarThumbnail({ path }: { path?: string | null }) {
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    setFailed(false);
  }, [path]);

  if (!path || failed) {
    return (
      <span
        aria-hidden="true"
        className="flex h-10 w-10 shrink-0 items-center justify-center rounded-lg border border-base-content/10 bg-base-200 text-base-content/50"
      >
        <FileArchive className="h-4 w-4" />
      </span>
    );
  }

  const src = /^https?:\/\//i.test(path) ? path : convertFileSrc(path);
  return (
    <img
      src={src}
      alt=""
      loading="lazy"
      onError={() => setFailed(true)}
      className="h-10 w-10 shrink-0 rounded-lg border border-base-content/10 bg-base-200 object-cover"
    />
  );
}

function priorityRank(
  download: DownloadsSidebarDownloadItem,
  tracked: DownloadsSidebarTrackedItem | undefined,
): number {
  if (tracked?.phase === 'installing') return 0;
  if (download.status === 'in_progress') return 1;
  if (download.status === 'requested') return 2;
  if (download.status === 'paused') return 3;
  if (tracked?.phase === 'awaiting_exclusive' || tracked?.phase === 'needs_review') return 4;
  if (download.status === 'failed' || tracked?.phase === 'failed') return 5;
  if (download.status === 'finished' || tracked?.phase === 'installed') return 6;
  return 7;
}

function isClearable(item: DownloadsSidebarDownloadItem): boolean {
  return (
    item.status === 'finished' ||
    item.status === 'failed' ||
    item.status === 'canceled' ||
    item.status === 'imported'
  );
}

export function DownloadsSidebar({
  open = true,
  layout = 'drawer',
  downloads,
  trackedInstalls = {},
  queuePositionById,
  title = 'Downloads',
  emptyLabel = 'No downloads yet',
  openFullLabel = 'Open Downloads',
  clearLabel = 'Clear',
  loadingSlot,
  isLoading = false,
  isRefreshing = false,
  isSuspended = false,
  isTogglingSuspend = false,
  pausePending = false,
  resumePending = false,
  cancelPending = false,
  retryPending = false,
  clearPending = false,
  returnFocusRef,
  onPause,
  onResume,
  onCancel,
  onRetry,
  onRemove,
  onOpenFile,
  onOpenLocation,
  onToggleSuspendAll,
  onRefresh,
  onClearFinished,
  onSelectModId,
  onOpenFullDownloads,
  onOpenModInbox,
  onClose,
}: DownloadsSidebarProps) {
  const { t } = useTranslation(['browser', 'common']);
  useEffect(() => {
    if (!open || layout !== 'drawer') return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        onClose();
        window.requestAnimationFrame(() => returnFocusRef?.current?.focus());
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [layout, open, onClose, returnFocusRef]);

  const sortedItems = useMemo(
    () =>
      [...downloads]
        .sort((a, b) => {
          const rankDiff =
            priorityRank(a, trackedInstalls[a.id]) - priorityRank(b, trackedInstalls[b.id]);
          if (rankDiff !== 0) return rankDiff;
          return (a.queue_order ?? 0) - (b.queue_order ?? 0);
        })
        .slice(0, 30),
    [downloads, trackedInstalls],
  );

  const clearableIds = useMemo(
    () => downloads.filter(isClearable).map((item) => item.id),
    [downloads],
  );

  const hasQueueable = useMemo(
    () => downloads.some((d) => d.status === 'in_progress' || d.status === 'requested'),
    [downloads],
  );

  const activeCount = useMemo(
    () =>
      downloads.filter(
        (d) =>
          d.status === 'requested' ||
          d.status === 'in_progress' ||
          trackedInstalls[d.id]?.phase === 'installing',
      ).length,
    [downloads, trackedInstalls],
  );

  if (!open) return null;

  const closeWithFocus = () => {
    onClose();
    if (layout === 'drawer') {
      window.requestAnimationFrame(() => returnFocusRef?.current?.focus());
    }
  };

  const asideElement = (
    <aside
      id={layout === 'drawer' ? undefined : 'download-manager-panel'}
      role={layout === 'drawer' ? 'dialog' : undefined}
      aria-modal={layout === 'drawer' ? 'true' : undefined}
      aria-label={title}
      className={
        layout === 'drawer'
          ? 'relative z-10 flex h-full w-96 max-w-[92vw] flex-col border-l border-base-content/15 bg-base-100 shadow-lg'
          : layout === 'docked'
            ? 'flex h-full min-h-0 w-[380px] shrink-0 flex-col border-l border-base-content/15 bg-base-100'
            : 'flex h-full min-h-0 w-full flex-col border-l border-base-content/15 bg-base-100'
      }
    >
      <header className="flex shrink-0 items-center justify-between gap-2 border-b border-base-content/10 px-4 py-3">
        <div className="flex min-w-0 items-center gap-2">
          {activeCount > 0 ? (
            <Loader2 className="h-4 w-4 shrink-0 animate-spin text-primary" aria-hidden="true" />
          ) : (
            <Download className="h-4 w-4 shrink-0 text-primary" aria-hidden="true" />
          )}
          <h2 className="truncate text-sm font-semibold text-base-content">
            {activeCount > 0 ? `${title} (${activeCount})` : title}
          </h2>
        </div>

        <div className="flex shrink-0 items-center gap-1">
          {onToggleSuspendAll && (hasQueueable || isSuspended) && (
            <button
              type="button"
              disabled={isTogglingSuspend}
              onClick={onToggleSuspendAll}
              title={isSuspended ? 'Resume all' : 'Pause all'}
              aria-label={isSuspended ? 'Resume all' : 'Pause all'}
              aria-pressed={isSuspended}
              className={`btn btn-xs btn-square ${
                isSuspended ? 'btn-primary' : 'btn-ghost text-base-content/70'
              }`}
            >
              {isSuspended ? <Play className="h-3.5 w-3.5" /> : <Pause className="h-3.5 w-3.5" />}
            </button>
          )}
          {onRefresh && (
            <button
              type="button"
              disabled={isRefreshing}
              onClick={onRefresh}
              title={t('browser:downloads.refresh', 'Refresh downloads')}
              aria-label={t('browser:downloads.refresh', 'Refresh downloads')}
              className="btn btn-ghost btn-xs btn-square text-base-content/70"
            >
              <RefreshCw className={`h-3.5 w-3.5 ${isRefreshing ? 'animate-spin' : ''}`} />
            </button>
          )}
          {clearableIds.length > 0 && onClearFinished && (
            <button
              type="button"
              disabled={clearPending}
              onClick={() => onClearFinished(clearableIds)}
              title={clearLabel}
              aria-label={clearLabel}
              className="btn btn-ghost btn-xs gap-1 text-[11px] text-base-content/70"
            >
              <Trash2 className="h-3 w-3" aria-hidden="true" />
              <span>{clearLabel}</span>
            </button>
          )}
          <button
            id={layout === 'drawer' ? undefined : 'download-panel-close-btn'}
            type="button"
            aria-label={t('common:actions.close', 'Close')}
            onClick={closeWithFocus}
            className="btn btn-ghost btn-xs btn-square"
          >
            <X className="h-4 w-4" aria-hidden="true" />
          </button>
        </div>
      </header>

      <div className="custom-scrollbar flex-1 space-y-2 overflow-y-auto p-3">
        {isLoading ? (
          (loadingSlot ?? (
            <div className="flex items-center justify-center py-12">
              <Loader2 className="h-5 w-5 animate-spin text-primary" aria-hidden="true" />
            </div>
          ))
        ) : sortedItems.length === 0 ? (
          <div className="flex flex-col items-center justify-center py-16 text-center text-base-content/60">
            <Download className="mb-2 h-8 w-8 opacity-40" aria-hidden="true" />
            <p className="text-xs font-medium">{emptyLabel}</p>
          </div>
        ) : (
          sortedItems.map((item) => {
            const tracked = trackedInstalls[item.id];
            const queuePos = queuePositionById.get(item.id);
            const isInstalling = tracked?.phase === 'installing';
            const isNeedsReview = tracked?.phase === 'needs_review';
            const isInstalled = tracked?.phase === 'installed' && item.status === 'finished';
            const isPaused = item.status === 'paused';
            const isQueued = item.status === 'requested';
            const isFailed = item.status === 'failed' || tracked?.phase === 'failed';
            const isFinished = item.status === 'finished';
            const isTransferActive = isQueued || item.status === 'in_progress';
            const hasTotal = Boolean(item.bytes_total && item.bytes_total > 0);
            const pct = hasTotal
              ? Math.min(100, Math.round((item.bytes_received / (item.bytes_total ?? 1)) * 100))
              : 0;
            const sizeText = hasTotal
              ? `${formatBytes(item.bytes_received)} / ${formatBytes(item.bytes_total ?? 0)}`
              : item.bytes_received > 0
                ? formatBytes(item.bytes_received)
                : '';
            const itemTitle = tracked?.modName || item.filename;
            const gbModId = item.gamebanana_item_id;
            const canOpenDetail = Boolean(gbModId && onSelectModId);

            let statusText = 'Queued';
            if (isInstalling) statusText = 'Installing...';
            else if (isNeedsReview) statusText = 'Review in Inbox';
            else if (isInstalled) statusText = 'Installed';
            else if (isFailed) statusText = 'Failed';
            else if (isPaused) statusText = 'Paused';
            else if (isQueued && queuePos) statusText = `Queued #${queuePos}`;
            else if (item.status === 'in_progress') {
              statusText = hasTotal ? `Downloading ${pct}%` : 'Downloading';
            } else if (isFinished) statusText = 'Downloaded';

            return (
              <div
                key={item.id}
                className="flex items-start gap-2.5 rounded-lg border border-base-content/10 bg-base-200/60 p-2.5"
              >
                <SidebarThumbnail path={item.thumbnail_path} />
                <div className="min-w-0 flex-1 space-y-1.5">
                  <div className="flex items-start justify-between gap-1.5">
                    <div className="min-w-0 flex-1">
                      {canOpenDetail && gbModId ? (
                        <button
                          type="button"
                          onClick={() => {
                            if (layout === 'drawer') onClose();
                            onSelectModId?.(gbModId);
                          }}
                          className="block max-w-full truncate text-left text-xs font-semibold text-base-content transition-colors hover:text-primary"
                          title={item.filename}
                        >
                          {itemTitle}
                        </button>
                      ) : onOpenFile && isFinished ? (
                        <button
                          type="button"
                          onClick={() => onOpenFile(item.id)}
                          className="block max-w-full truncate text-left text-xs font-semibold text-base-content transition-colors hover:text-primary"
                          title={item.filename}
                        >
                          {itemTitle}
                        </button>
                      ) : (
                        <p
                          className="truncate text-xs font-semibold text-base-content"
                          title={item.filename}
                        >
                          {itemTitle}
                        </p>
                      )}
                      <div className="flex items-center justify-between gap-2 text-[11px] tabular-nums">
                        <span
                          className={`truncate font-medium ${
                            isFailed
                              ? 'text-error'
                              : isPaused || isNeedsReview
                                ? 'text-warning'
                                : isInstalled || isFinished
                                  ? 'text-success'
                                  : isQueued
                                    ? 'text-base-content/70'
                                    : 'text-primary'
                          }`}
                        >
                          {statusText}
                        </span>
                        {sizeText && (item.status === 'in_progress' || isPaused) && (
                          <span className="shrink-0 font-mono text-[11px] text-base-content/70">
                            {sizeText}
                          </span>
                        )}
                      </div>
                      {isFailed && (item.error_msg || tracked?.error) && (
                        <p
                          className="mt-0.5 truncate text-[11px] text-error/90"
                          title={item.error_msg || tracked?.error || undefined}
                        >
                          {item.error_msg || tracked?.error}
                        </p>
                      )}
                    </div>
                    <div className="flex shrink-0 items-center gap-0.5">
                      {isFailed && onRetry && (
                        <button
                          type="button"
                          disabled={retryPending}
                          onClick={() => onRetry(item.id)}
                          title={t('common:actions.retry', 'Retry')}
                          aria-label={t('common:actions.retry', 'Retry')}
                          className="btn btn-ghost btn-xs btn-square h-6 min-h-6 w-6 text-primary"
                        >
                          <RotateCw className="h-3.5 w-3.5" aria-hidden="true" />
                        </button>
                      )}
                      {isFinished && onOpenLocation && (
                        <button
                          type="button"
                          onClick={() => onOpenLocation(item.id)}
                          title={t('browser:downloads.show_in_folder', 'Show in folder')}
                          aria-label={t('browser:downloads.show_in_folder', 'Show in folder')}
                          className="btn btn-ghost btn-xs btn-square h-6 min-h-6 w-6 text-base-content/70"
                        >
                          <FolderOpen className="h-3.5 w-3.5" aria-hidden="true" />
                        </button>
                      )}
                      {(isNeedsReview ||
                        (isFinished && (!tracked || tracked.action === 'download_only'))) && (
                        <button
                          type="button"
                          onClick={() => {
                            onClose();
                            onOpenModInbox();
                          }}
                          title={t('browser:downloads.open_mod_inbox', 'Open Mod Inbox')}
                          aria-label={t('browser:downloads.open_mod_inbox', 'Open Mod Inbox')}
                          className="btn btn-ghost btn-xs btn-square h-6 min-h-6 w-6 text-primary"
                        >
                          <Inbox className="h-3.5 w-3.5" aria-hidden="true" />
                        </button>
                      )}
                      {isInstalled && (
                        <CheckCircle2 className="h-4 w-4 text-success" aria-hidden="true" />
                      )}
                      {isFailed && (
                        <AlertCircle className="h-4 w-4 text-error" aria-hidden="true" />
                      )}
                      {item.status === 'in_progress' && item.can_resume && (
                        <button
                          type="button"
                          disabled={pausePending}
                          onClick={() => onPause(item.id)}
                          title={t('browser:downloads.pause', 'Pause')}
                          aria-label={t('browser:downloads.pause', 'Pause')}
                          className="btn btn-ghost btn-xs btn-square h-6 min-h-6 w-6"
                        >
                          <Pause className="h-3.5 w-3.5" aria-hidden="true" />
                        </button>
                      )}
                      {isPaused && (
                        <button
                          type="button"
                          disabled={resumePending}
                          onClick={() => onResume(item.id)}
                          title={t('browser:downloads.resume', 'Resume')}
                          aria-label={t('browser:downloads.resume', 'Resume')}
                          className="btn btn-ghost btn-xs btn-square h-6 min-h-6 w-6 text-primary"
                        >
                          <Play className="h-3.5 w-3.5" aria-hidden="true" />
                        </button>
                      )}
                      {(isTransferActive || isPaused) && (
                        <button
                          type="button"
                          disabled={cancelPending}
                          onClick={() => onCancel(item.id)}
                          title={t('common:actions.cancel', 'Cancel')}
                          aria-label={t('common:actions.cancel', 'Cancel')}
                          className="btn btn-ghost btn-xs btn-square h-6 min-h-6 w-6 text-error"
                        >
                          <X className="h-3.5 w-3.5" aria-hidden="true" />
                        </button>
                      )}
                      {!isTransferActive && !isPaused && onRemove && isClearable(item) && (
                        <button
                          type="button"
                          onClick={() => onRemove(item.id)}
                          title={t('browser:downloads.remove_from_list', 'Remove from list')}
                          aria-label={t('browser:downloads.remove_from_list', 'Remove from list')}
                          className="btn btn-ghost btn-xs btn-square h-6 min-h-6 w-6 text-base-content/55 hover:text-error"
                        >
                          <Trash2 className="h-3 w-3" aria-hidden="true" />
                        </button>
                      )}
                    </div>
                  </div>

                  {(isTransferActive || isPaused || isInstalling) && (
                    <progress
                      className={`progress h-1.5 w-full ${
                        isPaused ? 'progress-warning' : isQueued ? 'opacity-60' : 'progress-primary'
                      }`}
                      value={
                        isInstalling || (item.status === 'in_progress' && !hasTotal)
                          ? undefined
                          : isQueued
                            ? 0
                            : pct
                      }
                      max={100}
                    />
                  )}
                </div>
              </div>
            );
          })
        )}
      </div>

      <footer className="shrink-0 border-t border-base-content/10 bg-base-200/60 p-3">
        <button
          type="button"
          onClick={() => {
            onClose();
            onOpenFullDownloads();
          }}
          className="btn btn-primary btn-sm w-full gap-1.5"
        >
          <span>{openFullLabel}</span>
          <ArrowUpRight className="h-3.5 w-3.5" aria-hidden="true" />
        </button>
      </footer>
    </aside>
  );

  if (layout !== 'drawer') {
    return asideElement;
  }

  return (
    <div className="fixed inset-0 z-10010 flex justify-end">
      <div
        aria-hidden="true"
        onClick={closeWithFocus}
        className="absolute inset-0 bg-overlay-mask backdrop-blur-sm"
      />
      {asideElement}
    </div>
  );
}
