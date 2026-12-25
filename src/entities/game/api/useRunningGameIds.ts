import { useQuery } from '@tanstack/react-query';
import { commands } from '@/shared/api/tauri/bindings';
import { isDemoMode } from '@/shared/lib/appMode';

export const RUNNING_GAMES_QUERY_KEY = ['running-game-ids'] as const;

export function useRunningGameIds(enabled = true) {
  const query = useQuery({
    queryKey: RUNNING_GAMES_QUERY_KEY,
    queryFn: async () => {
      const ids = await commands.getRunningGameIds();
      return new Set(ids);
    },
    enabled: enabled && !isDemoMode,
    refetchInterval: 4000,
    refetchIntervalInBackground: false,
    refetchOnWindowFocus: true,
    staleTime: 2000,
  });

  const runningGameIds = query.data ?? EMPTY_SET;
  const isGameRunning = (gameId?: string | null) => Boolean(gameId && runningGameIds.has(gameId));

  return {
    runningGameIds,
    isGameRunning,
    isLoading: query.isLoading,
  };
}

const EMPTY_SET: ReadonlySet<string> = new Set<string>();
