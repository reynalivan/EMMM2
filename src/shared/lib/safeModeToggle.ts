import type { QueryClient } from '@tanstack/react-query';
import { commands } from '@/shared/api/tauri/bindings';
import { publishRuntimeTransition, SAFE_MODE_TRANSITION_EVENTS } from './queryRefresh';

const inFlightSafeModeByGame = new Map<string, Promise<boolean>>();

export async function toggleRuntimeSafeMode(
  queryClient: QueryClient,
  gameId: string,
): Promise<boolean> {
  const existing = inFlightSafeModeByGame.get(gameId);
  if (existing) {
    return existing;
  }
  const promise = (async () => {
    const nextSafeMode = await commands.toggleSafeMode(gameId);
    await publishRuntimeTransition(queryClient, SAFE_MODE_TRANSITION_EVENTS, {
      refetchType: 'active',
      gameId,
    });
    return nextSafeMode;
  })().finally(() => {
    inFlightSafeModeByGame.delete(gameId);
  });
  inFlightSafeModeByGame.set(gameId, promise);
  return promise;
}
