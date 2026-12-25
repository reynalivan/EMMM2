import { useMemo } from 'react';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import type { DashboardPayload } from '../model/dashboard';
import { isDemoMode } from '@/shared/lib/appMode';
import { publishQueryScopes } from '@/shared/lib/queryRefresh';
import { dashboardGateway } from '../api/dashboardGateway';
import { useAppStore } from '@/app/store';
import {
  clearDashboardSnapshot,
  readDashboardSnapshot,
  writeDashboardSnapshot,
} from './dashboardSnapshotCache';

const dashboardKeys = {
  all: ['dashboard-stats'] as const,
  forGame: (gameId: string | null) => ['dashboard-stats', gameId] as const,
};

/**
 * TanStack Query hook for dashboard data.
 * Fetches all dashboard data in a single IPC call.
 * Hydrates instantly from the last persisted snapshot (stale-while-revalidate)
 * so returning launches paint numbers immediately before SQLite returns.
 */
function isNotFoundError(error: unknown): boolean {
  if (typeof error === 'object' && error !== null && 'type' in error) {
    return (error as { type?: unknown }).type === 'NotFound';
  }
  return false;
}

export function useDashboardStats() {
  const queryClient = useQueryClient();
  const selectedGameId = useAppStore((state) => state.requestedGameId ?? state.activeGameId);
  const startupStoreInitializing = useAppStore((state) => state.startupStoreInitializing ?? false);
  const waitingForStartupGame = !isDemoMode && startupStoreInitializing && selectedGameId === null;
  const cachedSnapshot = useMemo(
    () => (isDemoMode ? null : readDashboardSnapshot()),
    // Re-read only when game identity or boot phase transitions.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [selectedGameId, waitingForStartupGame],
  );
  const matchingPlaceholder =
    cachedSnapshot && selectedGameId && cachedSnapshot.gameId === selectedGameId
      ? cachedSnapshot.payload
      : undefined;

  const query = useQuery<DashboardPayload>({
    queryKey: dashboardKeys.forGame(selectedGameId),
    queryFn: async () => {
      const requestGameId = selectedGameId;
      try {
        const payload = await dashboardGateway.getDashboardStats(requestGameId);
        if (!isDemoMode) {
          const state = useAppStore.getState();
          const currentGameId = state.requestedGameId ?? state.activeGameId;
          if (currentGameId === requestGameId) {
            if (requestGameId && payload?.stats?.total_games !== 0) {
              writeDashboardSnapshot(requestGameId, payload);
            } else if (payload?.stats?.total_games === 0) {
              clearDashboardSnapshot();
            }
          }
        }
        return payload;
      } catch (error) {
        if (!isDemoMode && isNotFoundError(error)) {
          const state = useAppStore.getState();
          const currentGameId = state.requestedGameId ?? state.activeGameId;
          if (currentGameId === requestGameId) {
            clearDashboardSnapshot();
          }
        }
        throw error;
      }
    },
    enabled: !waitingForStartupGame,
    placeholderData: matchingPlaceholder,
    staleTime: 30_000,
  });

  const refresh = () => {
    void publishQueryScopes(queryClient, ['dashboard']);
  };

  if (waitingForStartupGame && cachedSnapshot) {
    return {
      data: cachedSnapshot.payload,
      isLoading: false,
      isError: false,
      error: null,
      refresh,
    };
  }

  return {
    data: query.data,
    isLoading: waitingForStartupGame || query.isLoading,
    isError: query.isError,
    error: query.error,
    refresh,
  };
}
