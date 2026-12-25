import { commands } from '@/shared/api/tauri/bindings';
import { useAppStore } from '@/app/store';
import { useBrowserStore } from '@/entities/browser';
import { listen } from '@tauri-apps/api/event';
import { Webview } from '@tauri-apps/api/webview';
import { useQueryClient, useQuery, useMutation } from '@tanstack/react-query';
import { useEffect, useRef } from 'react';
import type { BrowserDownloadItem, DownloadStatusEvent, DownloadProgressEvent } from '../types';
import { publishQueryScopes } from '@/shared/lib/queryRefresh';
import { toast } from '@/shared/ui/toast';
import { useTranslation } from 'react-i18next';
import { getDownloadFailureMessageKey, isClearableDownloadItem } from '../downloadPresentation';
import { adoptOpenedBrowserTab } from '../utils/openBrowserTab';
import {
  clearDownloadSpeedEntry,
  downloadsQueryKey,
  recordDownloadProgressSample,
} from '@/entities/browser';

export { downloadsQueryKey };
import { isDemoMode } from '@/shared/lib/appMode';

interface UseDownloadsOptions {
  /** BrowserPage is the sole toast owner; nested download views stay silent. */
  showFeedback?: boolean;
  onOpenDownloads?: () => void;
  onOpenDiscover?: () => void;
  /** Exactly one mounted surface owns native event subscriptions for a game. */
  subscribe?: boolean;
  /** Refresh file presence automatically on window focus (enabled on visible Download views). */
  refetchOnWindowFocus?: boolean;
}

const progressByDownloadId = new Map<string, DownloadProgressEvent>();

function isTerminalStatus(status: BrowserDownloadItem['status']): boolean {
  return (
    status === 'finished' || status === 'failed' || status === 'canceled' || status === 'imported'
  );
}

export function mergeDownloadProgress(
  download: BrowserDownloadItem,
  progress: DownloadProgressEvent,
): BrowserDownloadItem {
  if (download.status !== 'in_progress') {
    return download;
  }

  return {
    ...download,
    bytes_received: progress.bytes_received,
    bytes_total: progress.bytes_total,
  };
}

function applyLatestProgress(download: BrowserDownloadItem): BrowserDownloadItem {
  if (isTerminalStatus(download.status)) {
    progressByDownloadId.delete(download.id);
    return download;
  }

  const progress = progressByDownloadId.get(download.id);
  if (!progress) return download;

  return mergeDownloadProgress(download, progress);
}

/** Fetches all browser downloads and subscribes to real-time Tauri events. */
export function useDownloads(
  gameId: string | null,
  {
    showFeedback = false,
    onOpenDownloads,
    onOpenDiscover,
    subscribe = true,
    refetchOnWindowFocus = false,
  }: UseDownloadsOptions = {},
) {
  const queryClient = useQueryClient();
  const { t } = useTranslation(['browser']);
  const announcedStatuses = useRef(new Set<string>());

  const query = useQuery({
    queryKey: downloadsQueryKey(gameId),
    // Refine the wire DTO's plain-string status to the frontend union once, here.
    queryFn: async () =>
      ((await commands.browserListDownloads(gameId!)) as BrowserDownloadItem[]).map(
        applyLatestProgress,
      ),
    enabled: Boolean(gameId),
    refetchOnWindowFocus,
  });

  const retryMutation = useMutation({
    mutationFn: (id: string) => commands.browserRetryDownload(id),
    onSuccess: async (_result, id) => {
      announcedStatuses.current.delete(`${id}:failed`);
      announcedStatuses.current.delete(`${id}:canceled`);
      await publishQueryScopes(queryClient, ['browserDownloads']);
    },
    onError: () => toast.error(t('downloads.feedback.retry_failed')),
  });
  const retryDownload = retryMutation.mutate;

  useEffect(() => {
    if (isDemoMode || !subscribe) {
      return;
    }

    let disposed = false;

    // Status changes are emitted after the backend persists the row. Upsert the optional
    // snapshot first so a just-queued row can render before a following progress event.
    const unlistenStatus = listen<DownloadStatusEvent>('browser:download-status', (event) => {
      if (disposed) return;
      const {
        download,
        error_msg: errorMessage,
        file_path: filePath,
        filename,
        game_id: eventGameId,
        can_resume: canResume,
        id,
        status,
      } = event.payload;
      if (status !== 'in_progress') {
        progressByDownloadId.delete(id);
        clearDownloadSpeedEntry(id);
      }

      if (isTerminalStatus(status)) {
        const tabsToClose = useBrowserStore.getState().completeHiddenActiveDownload(id);
        for (const tabLabel of tabsToClose) {
          void Webview.getByLabel(tabLabel)
            .then((webview) => webview?.close())
            .catch(() => undefined);
        }
      }

      const resolvedGameId = eventGameId ?? download?.game_id;
      if (resolvedGameId && resolvedGameId !== gameId) {
        if (isTerminalStatus(status)) {
          void publishQueryScopes(queryClient, ['browserDownloads']);
        }
        return;
      }

      queryClient.setQueryData<BrowserDownloadItem[]>(downloadsQueryKey(gameId), (old) => {
        if (download) {
          const next = applyLatestProgress({
            ...download,
            status,
            file_path: filePath ?? download.file_path,
            error_msg: errorMessage ?? download.error_msg,
            can_resume: canResume ?? download.can_resume,
          });
          const existing = old ?? [];
          const index = existing.findIndex((item) => item.id === next.id);
          if (index === -1) return [next, ...existing];

          return existing.map((item) => (item.id === next.id ? next : item));
        }

        return old?.map((item) =>
          item.id === id
            ? {
                ...item,
                status,
                file_path: filePath ?? item.file_path,
                error_msg: status === 'in_progress' ? null : (errorMessage ?? item.error_msg),
                can_resume: canResume ?? item.can_resume,
              }
            : item,
        );
      });

      void publishQueryScopes(queryClient, ['browserDownloads']);

      if (status === 'in_progress' || status === 'requested') {
        announcedStatuses.current.delete(`${id}:failed`);
        announcedStatuses.current.delete(`${id}:canceled`);
      }

      if (!showFeedback || status === 'in_progress' || status === 'requested') return;

      const announcementKey = `${id}:${status}`;
      if (announcedStatuses.current.has(announcementKey)) return;
      announcedStatuses.current.add(announcementKey);

      if (!onOpenDownloads) return;

      const cachedFilename = queryClient
        .getQueryData?.<BrowserDownloadItem[]>(downloadsQueryKey(gameId))
        ?.find((item) => item.id === id)?.filename;
      const name =
        filename ?? download?.filename ?? cachedFilename ?? t('downloads.feedback.this_file');
      const openDownloadsAction = {
        label: t('downloads.view_detail'),
        onClick: onOpenDownloads,
      };

      if (status === 'finished') {
        toast.withAction(
          'success',
          t('downloads.feedback.finished', { filename: name }),
          openDownloadsAction,
        );
      } else if (status === 'failed') {
        toast.withAction(
          'error',
          t(getDownloadFailureMessageKey(errorMessage ?? download?.error_msg ?? null)),
          {
            label: t('downloads.retry'),
            onClick: () => retryDownload(id),
          },
        );
      } else if (status === 'canceled') {
        toast.withAction(
          'info',
          t('downloads.feedback.canceled', { filename: name }),
          openDownloadsAction,
        );
      }
    });

    // ponytail: byte counters are the one thing still patched into the cache.
    // download_handler.rs emits progress at ~10Hz per active download; invalidating
    // on each would refetch the whole list dozens of times a second. Every other
    // field on the row still comes from a refetch driven by the status event.
    const unlistenProgress = listen<DownloadProgressEvent>('browser:download-progress', (event) => {
      if (disposed) return;
      progressByDownloadId.set(event.payload.id, event.payload);
      recordDownloadProgressSample(
        event.payload.id,
        event.payload.bytes_received,
        Date.now(),
        event.payload.disk_bytes_written ?? event.payload.bytes_received,
      );
      queryClient.setQueryData<BrowserDownloadItem[]>(downloadsQueryKey(gameId), (old) =>
        old?.map((download) => {
          if (download.id !== event.payload.id) {
            return download;
          }
          if (isTerminalStatus(download.status)) {
            progressByDownloadId.delete(download.id);
            clearDownloadSpeedEntry(download.id);
            return download;
          }
          return mergeDownloadProgress(download, event.payload);
        }),
      );
    });

    const unlistenSourceRefresh = listen<{
      id: string;
      game_id?: string;
      filename?: string;
      mode?: string;
      tab_label?: string;
      url?: string | null;
    }>('browser:download-source-refresh-requested', (event) => {
      if (disposed) return;
      const { game_id: eventGameId, filename, tab_label: tabLabel, url } = event.payload;
      if (eventGameId && eventGameId !== gameId) return;

      const resolvedName = filename ?? t('downloads.feedback.this_file');
      if (tabLabel) {
        void adoptOpenedBrowserTab({
          label: tabLabel,
          url: url ?? '',
          title: resolvedName,
          expectedGameId: gameId,
        });
      }

      if (!showFeedback) return;
      const message = t('downloads.feedback.source_reopened_for_retry', {
        filename: resolvedName,
      });
      if (onOpenDiscover) {
        toast.withAction('info', message, {
          label: t('tabs.discover'),
          onClick: () => {
            if (tabLabel && useBrowserStore.getState().tabs.some((tab) => tab.id === tabLabel)) {
              useBrowserStore.getState().setActiveTab(tabLabel);
            }
            useBrowserStore.getState().closeDownloadPanel();
            onOpenDiscover();
          },
        });
        return;
      }
      toast.info(message);
    });

    const register = (promise: Promise<() => void>) =>
      promise
        .then((unlisten) => {
          if (disposed) {
            unlisten();
            return undefined;
          }
          return unlisten;
        })
        .catch(() => undefined);

    const registered = [
      register(unlistenStatus),
      register(unlistenProgress),
      register(unlistenSourceRefresh),
    ];

    return () => {
      disposed = true;
      for (const promise of registered) {
        void promise.then((unlisten) => unlisten?.());
      }
    };
  }, [
    gameId,
    onOpenDiscover,
    onOpenDownloads,
    queryClient,
    retryDownload,
    showFeedback,
    subscribe,
    t,
  ]);

  // --- Mutations ---

  const deleteMutation = useMutation({
    mutationFn: ({ id, deleteFile }: { id: string; deleteFile: boolean }) =>
      commands.browserDeleteDownload(id, deleteFile),
    onSuccess: async () => publishQueryScopes(queryClient, ['browserDownloads']),
    onError: () => toast.error(t('downloads.feedback.delete_failed')),
  });

  const cancelMutation = useMutation({
    mutationFn: (id: string) => commands.browserCancelDownload(id, false),
    onSuccess: async () => publishQueryScopes(queryClient, ['browserDownloads']),
    onError: () => toast.error(t('downloads.feedback.cancel_failed')),
  });

  const pauseMutation = useMutation({
    mutationFn: (id: string) => commands.browserPauseDownload(id),
    onError: () => toast.error(t('downloads.feedback.pause_failed')),
  });

  const resumeMutation = useMutation({
    mutationFn: (id: string) => commands.browserResumeDownload(id),
    onError: () => toast.error(t('downloads.feedback.resume_failed')),
  });

  const reorderMutation = useMutation({
    mutationFn: ({ id, beforeId }: { id: string; beforeId: string | null }) =>
      commands.browserReorderQueuedDownload(id, beforeId),
    onSuccess: async () => publishQueryScopes(queryClient, ['browserDownloads']),
    onError: () => toast.error(t('downloads.feedback.reorder_failed')),
  });

  const refreshLinkMutation = useMutation({
    mutationFn: (id: string) => commands.browserRefreshDownloadLink(id),
    onError: () => toast.error(t('downloads.feedback.refresh_link_failed')),
  });

  const openSourceMutation = useMutation({
    mutationFn: async (id: string) => {
      const targetGameId = gameId;
      const item = queryClient
        .getQueryData?.<BrowserDownloadItem[]>(downloadsQueryKey(targetGameId))
        ?.find((entry) => entry.id === id);
      const label = await commands.browserOpenDownloadSource(id);
      return {
        label,
        targetGameId,
        url: item?.source_url || '',
        title: item?.filename || t('tabs.loading'),
      };
    },
    onSuccess: async ({ label, targetGameId, url, title }) => {
      const adopted = await adoptOpenedBrowserTab({
        label,
        url,
        title,
        expectedGameId: targetGameId,
      });
      if (!adopted) return;
      const browserState = useBrowserStore.getState();
      browserState.closeDownloadPanel();
      if (useAppStore.getState().workspaceView !== 'browser') {
        useAppStore.getState().setWorkspaceView('browser');
      }
    },
    onError: () => toast.error(t('downloads.feedback.open_source_failed')),
  });

  const renameMutation = useMutation({
    mutationFn: ({ id, filename }: { id: string; filename: string }) =>
      commands.browserRenameDownload(id, filename),
    onSuccess: async () => publishQueryScopes(queryClient, ['browserDownloads']),
    onError: () => toast.error(t('downloads.feedback.rename_failed')),
  });

  const openFileMutation = useMutation({
    mutationFn: (id: string) => commands.browserOpenDownloadFile(id),
    onError: () => toast.error(t('downloads.feedback.open_file_failed')),
  });

  const openLocationMutation = useMutation({
    mutationFn: (id: string) => commands.browserOpenDownloadLocation(id),
    onError: () => toast.error(t('downloads.feedback.open_location_failed')),
  });

  const clearFinishedMutation = useMutation({
    mutationFn: async (itemsToClear: ReadonlyArray<BrowserDownloadItem>) => {
      const clearableIds = itemsToClear
        .filter((item) => isClearableDownloadItem(item))
        .map((item) => item.id);
      const results = await Promise.allSettled(
        clearableIds.map((id) => commands.browserDeleteDownload(id, false)),
      );
      const failedCount = results.filter((result) => result.status === 'rejected').length;
      return { failedCount };
    },
    onSuccess: ({ failedCount }) => {
      if (failedCount > 0) {
        toast.error(t('downloads.feedback.delete_failed'));
      }
    },
    onError: () => toast.error(t('downloads.feedback.delete_failed')),
    onSettled: async () => publishQueryScopes(queryClient, ['browserDownloads']),
  });

  const refreshDownloads = async () => {
    const result = await query.refetch();
    if (result.error) {
      toast.error(t('downloads.feedback.refresh_failed'));
    }
  };

  const downloads = query.data ?? [];

  return {
    downloads,
    deleteDownload: deleteMutation.mutate,
    cancelDownload: cancelMutation.mutate,
    pauseDownload: pauseMutation.mutate,
    resumeDownload: resumeMutation.mutate,
    reorderQueuedDownload: reorderMutation.mutate,
    refreshDownloadLink: refreshLinkMutation.mutate,
    openDownloadSource: openSourceMutation.mutate,
    renameDownload: renameMutation.mutateAsync,
    openDownloadFile: openFileMutation.mutate,
    openDownloadLocation: openLocationMutation.mutate,
    clearFinishedDownloads: clearFinishedMutation.mutate,
    isClearingFinished: clearFinishedMutation.isPending,
    retryDownload,
    refreshDownloads,
    isLoading: query.isLoading,
    isRefreshing: query.isRefetching,
    activeCount: downloads.filter((download) => download.status === 'in_progress').length,
    queuedCount: downloads.filter((download) => download.status === 'requested').length,
  };
}
