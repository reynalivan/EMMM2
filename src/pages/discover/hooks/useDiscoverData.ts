import { useCallback } from 'react';
import { keepPreviousData, useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { commands } from '@/shared/api/tauri/bindings';
import type {
  BrowserDownloadDto,
  CanonicalClassificationCatalogEntry,
  DiscoverCategoryDto,
  DiscoverDownloadRequest,
  DiscoverFeedResponse,
  DiscoverModBackupDto,
  DiscoverModDetailDto,
} from '@/shared/api/tauri/bindings';
import type { ObjectSummary } from '@/entities/game-object';
import { formatAppError } from '@/shared/lib/appError';
import { publishQueryInvalidations, publishQueryScopes } from '@/shared/lib/queryRefresh';
import { toast } from '@/shared/ui/toast';

function shouldRetryDiscoverError(failureCount: number, error: unknown): boolean {
  if (failureCount >= 1) return false;
  const msg = formatAppError(error);
  return !/\bhttp\s*(403|404|429|5\d{2})\b|\b(403|404|429)\b|rate-limited|server unavailable|maintenance|html response/i.test(
    msg,
  );
}

export function useDiscoverCategories(gameId: string | null) {
  return useQuery<DiscoverCategoryDto[]>({
    queryKey: ['discover-categories', gameId],
    enabled: Boolean(gameId),
    staleTime: 15 * 60_000,
    retry: shouldRetryDiscoverError,
    queryFn: async () => {
      if (!gameId) return [];
      return commands.discoverGetCategories(gameId);
    },
  });
}

export function useDiscoverSubcategories(parentCategoryId: number | null) {
  return useQuery<DiscoverCategoryDto[]>({
    queryKey: ['discover-subcategories', parentCategoryId],
    enabled: parentCategoryId !== null && parentCategoryId > 0,
    staleTime: 15 * 60_000,
    retry: shouldRetryDiscoverError,
    queryFn: async () => {
      if (!parentCategoryId) return [];
      return commands.discoverGetSubcategories(parentCategoryId);
    },
  });
}

export function useDiscoverSearchSuggestions(gameId: string | null, query: string) {
  const trimmed = query.trim();
  return useQuery<string[]>({
    queryKey: ['discover-search-suggestions', gameId, trimmed.toLowerCase()],
    enabled: Boolean(gameId) && trimmed.length >= 2,
    staleTime: 5 * 60_000,
    retry: false,
    queryFn: async () => {
      if (!gameId || trimmed.length < 2) return [];
      return commands.discoverGetSearchSuggestions(gameId, trimmed);
    },
  });
}

export function useDiscoverFileContents(fileId: number | null, enabled: boolean) {
  return useQuery<string[]>({
    queryKey: ['discover-file-contents', fileId],
    enabled: enabled && fileId !== null && fileId > 0,
    staleTime: 15 * 60_000,
    retry: shouldRetryDiscoverError,
    queryFn: async () => {
      if (!fileId) return [];
      return commands.discoverGetFileContents(fileId);
    },
  });
}

export function useDiscoverFeed(params: {
  gameId: string | null;
  page: number;
  perPage: number;
  sort: string;
  categoryId?: number;
  search?: string;
  authorId?: number;
  featuredOnly?: boolean;
}) {
  return useQuery<DiscoverFeedResponse>({
    queryKey: [
      'discover-feed',
      params.gameId,
      params.page,
      params.perPage,
      params.sort,
      params.categoryId ?? null,
      params.search ?? '',
      params.authorId ?? null,
      params.featuredOnly ?? false,
    ],
    enabled: Boolean(params.gameId),
    staleTime: 2 * 60_000,
    retry: shouldRetryDiscoverError,
    placeholderData: keepPreviousData,
    queryFn: async () => {
      if (!params.gameId) {
        return { items: [], total: 0, page: 1, is_complete: true };
      }
      return commands.discoverGetFeed({
        game_id: params.gameId,
        page: params.page,
        per_page: params.perPage,
        sort: params.sort,
        category_id: params.categoryId ?? null,
        search: params.search?.trim() ? params.search.trim() : null,
        author_id: params.authorId ?? null,
        featured_only: params.featuredOnly ?? null,
      });
    },
  });
}

export const DISCOVER_DETAIL_STALE_TIME = 5 * 60_000;

export function useDiscoverModDetail(modId: number | null) {
  return useQuery<DiscoverModDetailDto>({
    queryKey: ['discover-mod-detail', modId],
    enabled: modId !== null && modId > 0,
    staleTime: DISCOVER_DETAIL_STALE_TIME,
    retry: shouldRetryDiscoverError,
    queryFn: async () => commands.discoverGetModDetail(modId ?? 0),
  });
}

export const discoverKeys = {
  knownIds: (gameId: string | null) => ['discover-known-ids', gameId] as const,
};

export function useDiscoverKnownIds(gameId: string | null) {
  return useQuery<Set<number>>({
    queryKey: discoverKeys.knownIds(gameId),
    enabled: Boolean(gameId),
    staleTime: 15_000,
    queryFn: async () => {
      if (!gameId) return new Set<number>();
      const ids = await commands.discoverListKnownGbIds(gameId);
      return new Set(ids);
    },
  });
}

export function useDiscoverObjects(gameId: string | null) {
  return useQuery<ObjectSummary[]>({
    queryKey: ['objects', 'list', gameId, 'discover'],
    enabled: Boolean(gameId),
    staleTime: 60_000,
    queryFn: async () => {
      if (!gameId) return [];
      const result = await commands.getObjectsCmd({
        game_id: gameId,
        search_query: null,
        object_type: null,
        meta_filters: null,
        sort_by: 'name',
        status_filter: null,
        has_updates_only: null,
      });
      return result.objects;
    },
  });
}

export function useDiscoverCanonicalCatalog(gameId: string | null) {
  return useQuery<CanonicalClassificationCatalogEntry[]>({
    queryKey: ['canonical-catalog', gameId],
    enabled: Boolean(gameId),
    staleTime: 10 * 60_000,
    retry: false,
    queryFn: async () => {
      if (!gameId || typeof commands.listCanonicalClassificationCatalog !== 'function') {
        return [];
      }
      return commands.listCanonicalClassificationCatalog(gameId);
    },
  });
}

export function useDiscoverDownloads(gameId: string | null) {
  return useQuery<BrowserDownloadDto[]>({
    queryKey: ['browser-downloads', gameId],
    enabled: Boolean(gameId),
    staleTime: 5_000,
    refetchInterval: (query) => {
      const rows = query.state.data ?? [];
      const hasActive = rows.some((d) => d.status === 'requested' || d.status === 'in_progress');
      return hasActive ? 2_500 : false;
    },
    queryFn: async () => {
      if (!gameId) return [];
      return commands.browserListDownloads(gameId);
    },
  });
}

export function useDiscoverDownloadMutation(gameId: string | null) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (request: DiscoverDownloadRequest) =>
      commands.discoverDownloadModFile(request),
    onSuccess: () => {
      if (gameId) {
        void publishQueryScopes(queryClient, ['browserDownloads']);
      }
    },
  });
}

export function usePrefetchDiscoverModDetail() {
  const queryClient = useQueryClient();
  return useCallback(
    (modId: number) => {
      if (modId <= 0) return;
      void queryClient.prefetchQuery({
        queryKey: ['discover-mod-detail', modId],
        staleTime: DISCOVER_DETAIL_STALE_TIME,
        retry: false,
        queryFn: async () => commands.discoverGetModDetail(modId),
      });
    },
    [queryClient],
  );
}

export function usePrefetchDiscoverFeed() {
  const queryClient = useQueryClient();
  return useCallback(
    (params: {
      gameId: string;
      page: number;
      perPage: number;
      sort: string;
      categoryId?: number;
      search?: string;
      authorId?: number;
      featuredOnly?: boolean;
    }) => {
      void queryClient.prefetchQuery({
        queryKey: [
          'discover-feed',
          params.gameId,
          params.page,
          params.perPage,
          params.sort,
          params.categoryId ?? null,
          params.search ?? '',
          params.authorId ?? null,
          params.featuredOnly ?? false,
        ],
        staleTime: 2 * 60_000,
        retry: false,
        queryFn: async () =>
          commands.discoverGetFeed({
            game_id: params.gameId,
            page: params.page,
            per_page: params.perPage,
            sort: params.sort,
            category_id: params.categoryId ?? null,
            search: params.search?.trim() ? params.search.trim() : null,
            author_id: params.authorId ?? null,
            featured_only: params.featuredOnly ?? null,
          }),
      });
    },
    [queryClient],
  );
}

export function useDiscoverTransferControls(gameId: string | null) {
  const queryClient = useQueryClient();
  const refresh = () => {
    if (gameId) void publishQueryScopes(queryClient, ['browserDownloads']);
  };
  const showError = (err: unknown) => toast.error(formatAppError(err));
  const useTransferMutation = <TResult>(mutationFn: (id: string) => Promise<TResult>) =>
    useMutation({ mutationFn, onSuccess: refresh, onError: showError });

  const clearDownloads = useMutation({
    mutationFn: async (ids: string[]) => {
      const results = await Promise.allSettled(
        ids.map((id) => commands.browserDeleteDownload(id, false)),
      );
      const succeeded = results.filter((r) => r.status === 'fulfilled').length;
      const failed = results.length - succeeded;
      return { succeeded, failed };
    },
    onSuccess: refresh,
  });

  return {
    pauseDownload: useTransferMutation((id) => commands.browserPauseDownload(id)),
    resumeDownload: useTransferMutation((id) => commands.browserResumeDownload(id)),
    cancelDownload: useTransferMutation((id) => commands.browserCancelDownload(id, false)),
    retryDownload: useTransferMutation((id) => commands.browserRetryDownload(id)),
    removeDownload: useTransferMutation((id) => commands.browserDeleteDownload(id, false)),
    clearDownloads,
  };
}

export function useDiscoverModBackups(gameId: string | null) {
  return useQuery<DiscoverModBackupDto[]>({
    queryKey: ['discover-mod-backups', gameId],
    enabled: Boolean(gameId),
    staleTime: 10_000,
    queryFn: async () => {
      if (!gameId) return [];
      return commands.discoverListModBackups(gameId);
    },
  });
}

export function useDeleteModBackup(gameId: string | null) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (backupId: string) => {
      if (!gameId) return false;
      return commands.discoverDeleteModBackup(gameId, backupId);
    },
    onSuccess: () => {
      if (gameId) {
        void publishQueryInvalidations(queryClient, [['discover-mod-backups', gameId]], 'active');
      }
    },
  });
}

export function useDeleteAllModBackups(gameId: string | null) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async () => {
      if (!gameId) return 0;
      return commands.discoverDeleteAllModBackups(gameId);
    },
    onSuccess: () => {
      if (gameId) {
        void publishQueryInvalidations(queryClient, [['discover-mod-backups', gameId]], 'active');
      }
    },
  });
}

export function useRestoreModBackup(gameId: string | null) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (backupId: string) => {
      if (!gameId) throw new Error('No active game selected');
      return commands.discoverRestoreModBackup(gameId, backupId);
    },
    onSuccess: () => {
      if (gameId) {
        void publishQueryInvalidations(
          queryClient,
          [
            ['discover-mod-backups', gameId],
            ['mod-updates', gameId],
            discoverKeys.knownIds(gameId),
          ],
          'active',
        );
        void publishQueryScopes(queryClient, [
          'workspaceViewModel',
          'folderStructure',
          'objectRows',
          'objectCounts',
        ]);
      }
    },
  });
}
