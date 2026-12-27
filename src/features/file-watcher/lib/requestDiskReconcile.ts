import type { QueryClient } from '@tanstack/react-query';
import { useAppStore } from '@/app/store';
import type { GameConfig } from '@/entities/game';
import type { DiskReconcileResult } from '@/shared/api/tauri/bindings';
import {
  runCoordinatedDiskReconcile,
  type CoordinatedDiskReconcileRequest,
} from '@/shared/lib/diskReconcileCoordinator';
import { applyDiskReconcileResult } from '../hooks/useFileWatcher';

export interface RequestDiskReconcileParams extends CoordinatedDiskReconcileRequest {
  queryClient: QueryClient;
  activeGame: GameConfig | null;
  presentRepairDialogs?: boolean;
}

export interface RequestDiskReconcileOutcome {
  result: DiskReconcileResult;
  applied: boolean;
  isStillActiveGame: boolean;
}

/**
 * Unified frontend seam for manual/action-triggered disk reconciles.
 * Routes through the single-flight coordinator and verifies the live active game
 * before applying UI-facing side effects so game switches never corrupt state.
 */
export async function requestDiskReconcile({
  gameId,
  reason,
  scopePaths = null,
  forceFull = false,
  queryClient,
  activeGame,
  presentRepairDialogs = true,
}: RequestDiskReconcileParams): Promise<RequestDiskReconcileOutcome> {
  const result = await runCoordinatedDiskReconcile({
    gameId,
    reason,
    scopePaths,
    forceFull,
  });
  const liveActiveGameId = useAppStore.getState().activeGameId;
  const isStillActiveGame = liveActiveGameId === gameId;
  const activeGameForResult = isStillActiveGame && activeGame?.id === gameId ? activeGame : null;
  const applied =
    presentRepairDialogs && isStillActiveGame
      ? applyDiskReconcileResult(result, queryClient, activeGameForResult)
      : applyDiskReconcileResult(
          result,
          queryClient,
          activeGameForResult,
          false,
          activeGame?.id === gameId ? activeGame.mod_path : undefined,
        );
  return { result, applied, isStillActiveGame };
}
