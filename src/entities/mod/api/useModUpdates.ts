import { useEffect } from 'react';
import { listen } from '@tauri-apps/api/event';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { commands } from '@/shared/api/tauri/bindings';
import type {
  ArchiveCandidateMatchDto,
  DiscoverFileEntryDto,
  ModUpdateCheckDto,
  PendingGameUpdateDto,
} from '@/shared/api/tauri/bindings.gen';
import { isDemoMode } from '@/shared/lib/appMode';
import { publishQueryInvalidations, publishQueryScopes } from '@/shared/lib/queryRefresh';

export const modUpdateKeys = {
  all: ['mod-updates'] as const,
  game: (gameId: string) => ['mod-updates', gameId] as const,
};

export function useModUpdates(gameId: string | null | undefined) {
  const queryClient = useQueryClient();

  useEffect(() => {
    if (!gameId || isDemoMode) return;
    let active = true;
    let unlisten: (() => void) | undefined;

    void listen<string>('mod-updates:changed', (event) => {
      if (!active || event.payload !== gameId) return;
      void publishQueryInvalidations(queryClient, [modUpdateKeys.game(gameId)], 'active');
    })
      .then((dispose) => {
        if (active) unlisten = dispose;
        else dispose();
      })
      .catch((error: unknown) => {
        if (active) console.error('Failed to subscribe to mod update events', error);
      });

    return () => {
      active = false;
      unlisten?.();
    };
  }, [gameId, queryClient]);

  return useQuery<ModUpdateCheckDto[]>({
    queryKey: gameId ? modUpdateKeys.game(gameId) : modUpdateKeys.all,
    queryFn: () => {
      if (!gameId) return Promise.resolve([]);
      return commands.discoverListModUpdates(gameId);
    },
    enabled: Boolean(gameId),
    staleTime: 30_000,
  });
}

export function useCheckModUpdates(gameId: string | null | undefined) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({ modIds, force }: { modIds?: string[]; force?: boolean }) => {
      if (!gameId) throw new Error('No active game selected');
      return commands.discoverCheckModUpdates(gameId, modIds ?? null, force ?? true);
    },
    onSuccess: (summary) => {
      if (gameId) {
        queryClient.setQueryData(modUpdateKeys.game(gameId), summary.items);
      }
    },
  });
}

export function useDismissModUpdate(gameId: string | null | undefined) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (modId: string) => commands.discoverDismissModUpdate(modId),
    onSuccess: () => {
      if (gameId) {
        void publishQueryInvalidations(queryClient, [modUpdateKeys.game(gameId)], 'active');
      }
    },
  });
}

export function useDownloadModUpdateFile(gameId: string | null | undefined) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({ modId, fileId }: { modId: string; fileId: number }) =>
      commands.discoverDownloadModUpdateFile(modId, fileId),
    onSuccess: () => {
      if (gameId) {
        void publishQueryScopes(queryClient, ['browserDownloads']);
      }
    },
  });
}

export function usePendingGameUpdates(gameId: string | null | undefined) {
  return useQuery<PendingGameUpdateDto[]>({
    queryKey: ['pending-game-updates', gameId ?? null],
    queryFn: async () => {
      if (!gameId || typeof commands.discoverListPendingGameUpdates !== 'function') {
        return [];
      }
      const res = await commands.discoverListPendingGameUpdates(gameId);
      return Array.isArray(res) ? res : [];
    },
    enabled: Boolean(gameId) && !isDemoMode,
    refetchInterval: 15_000,
  });
}

const AUTO_CHECK_STORAGE_PREFIX = 'emmm:mod-updates:last-auto-check:';
const AUTO_CHECK_INTERVAL_MS = 12 * 60 * 60 * 1000;
const AUTO_CHECK_STARTUP_DELAY_MS = 3_500;

export function useAutoModUpdateCheck(gameId: string | null | undefined, isOnline = true) {
  const queryClient = useQueryClient();

  useEffect(() => {
    if (!gameId || isDemoMode || !isOnline) return;
    if (typeof commands.discoverCheckModUpdates !== 'function') return;

    const storageKey = `${AUTO_CHECK_STORAGE_PREFIX}${gameId}`;
    try {
      const lastRaw = window.localStorage.getItem(storageKey);
      const lastMs = lastRaw ? Number(lastRaw) : 0;
      if (Number.isFinite(lastMs) && Date.now() - lastMs < AUTO_CHECK_INTERVAL_MS) {
        return;
      }
    } catch {
      // Ignore storage access errors in restricted environments.
    }

    let cancelled = false;
    const timer = window.setTimeout(() => {
      if (cancelled) return;
      void commands
        .discoverCheckModUpdates(gameId, null, false)
        .then((summary) => {
          if (cancelled) return;
          try {
            window.localStorage.setItem(storageKey, String(Date.now()));
          } catch {
            // Ignore storage write errors.
          }
          if (summary?.items) {
            queryClient.setQueryData(modUpdateKeys.game(gameId), summary.items);
          }
        })
        .catch((error: unknown) => {
          if (!cancelled) console.warn('Automatic mod update check failed', error);
        });
    }, AUTO_CHECK_STARTUP_DELAY_MS);

    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [gameId, isOnline, queryClient]);
}

export function useCancelPendingGameUpdate(gameId: string | null | undefined) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (queueId: string) => commands.discoverCancelPendingGameUpdate(queueId),
    onSuccess: () => {
      void publishQueryInvalidations(
        queryClient,
        [['pending-game-updates', gameId ?? null]],
        'active',
      );
    },
  });
}

export async function matchUpdateCandidates(
  sourceSize: number | null,
  sourceLines: string[],
  candidates: DiscoverFileEntryDto[],
  candidateListings: Record<string, string[]>,
): Promise<ArchiveCandidateMatchDto[]> {
  if (typeof commands.discoverMatchUpdateCandidates !== 'function') {
    return [];
  }
  return commands.discoverMatchUpdateCandidates(
    sourceSize,
    sourceLines,
    candidates,
    candidateListings,
  );
}
