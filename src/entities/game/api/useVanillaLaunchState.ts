import { useMutation, useQuery } from '@tanstack/react-query';
import { commands } from '@/shared/api/tauri/bindings';
import { useTauriEvent } from '@/shared/lib/hooks/useTauriEvent';

export const VANILLA_LAUNCH_QUERY_KEY = 'vanillaLaunchState';

export function useVanillaLaunchState(gameId: string | null | undefined) {
  const query = useQuery({
    queryKey: [VANILLA_LAUNCH_QUERY_KEY, gameId],
    queryFn: async () => {
      const fn = commands.getVanillaLaunchState;
      if (typeof fn !== 'function') return null;
      return (await fn(gameId!)) ?? null;
    },
    enabled: Boolean(gameId),
    staleTime: 10_000,
  });

  useTauriEvent<string>('vanilla-launch:state-changed', (event) => {
    if (!gameId || event.payload === gameId) {
      void query.refetch();
      window.dispatchEvent(new CustomEvent('emmm:manual-sync-mods'));
    }
  });

  const restoreMutation = useMutation({
    mutationFn: () => commands.restoreVanillaLaunchState(gameId!),
    onSuccess: () => {
      void query.refetch();
      window.dispatchEvent(new CustomEvent('emmm:manual-sync-mods'));
    },
  });

  return {
    vanillaState: query.data ?? null,
    isRestoring: restoreMutation.isPending,
    restoreMods: restoreMutation.mutateAsync,
  };
}
