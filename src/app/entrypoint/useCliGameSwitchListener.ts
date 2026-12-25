import { useEffect } from 'react';
import type { QueryClient } from '@tanstack/react-query';
import { useAppStore } from '@/app/store';
import { isDemoMode } from '@/shared/lib/appMode';
import { subscribeTauriEvent } from '@/shared/lib/hooks/useTauriEvent';
import { publishQueryScopes } from '@/shared/lib/queryRefresh';

export function useCliGameSwitchListener(queryClient: QueryClient): void {
  useEffect(() => {
    if (isDemoMode) return;
    return subscribeTauriEvent<{ gameId: string }>('cli:switch-game', ({ payload }) => {
      if (!payload?.gameId) return;
      const store = useAppStore.getState();
      if (store.activeGameId !== payload.gameId) {
        void store
          .setActiveGameId(payload.gameId, { deferWorkspacePrefetch: true })
          .then(() =>
            publishQueryScopes(
              queryClient,
              [
                'settings',
                'workspaceViewModel',
                'folderStructure',
                'collections',
                'collectionRuntime',
                'dashboard',
                'objectRows',
                'objectCounts',
              ],
              'active',
            ),
          )
          .catch((error: unknown) => {
            console.error('Failed to sync CLI game switch', error);
          });
      } else {
        void publishQueryScopes(queryClient, ['settings'], 'all');
      }
    });
  }, [queryClient]);
}
