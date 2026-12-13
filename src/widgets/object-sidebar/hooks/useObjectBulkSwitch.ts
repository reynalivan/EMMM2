import { useCallback, useRef, useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import { useAppStore } from '@/app/store';
import { useActiveGame } from '@/entities/game';
import {
  admitWorkspaceIntentOverride,
  applyWorkspaceSwitchEffects,
  clearObjectBulkPendingDesired,
  executeWorkspaceObjectBulkSwitch,
  nextWorkspaceIntentRevision,
  setObjectBulkPendingDesired,
} from '@/features/workspace-runtime';
import { toast } from '@/shared/ui/toast';
import type { BulkDeps, GameSwitchDrain } from './objectBulkHelpers';

export function useObjectBulkSwitch(objects: BulkDeps['objects']) {
  const { t } = useTranslation(['objects']);
  const { activeGame } = useActiveGame();
  const queryClient = useQueryClient();
  const switchDrains = useRef(new Map<string, GameSwitchDrain>());
  const [pendingSwitchGames, setPendingSwitchGames] = useState<Set<string>>(() => new Set());
  const isBulkSwitchPending = activeGame ? pendingSwitchGames.has(activeGame.id) : false;

  const runBulkSwitch = useCallback(
    (ids: Set<string>, enable: boolean): Promise<void> => {
      if (!activeGame) {
        return Promise.resolve();
      }

      const objectIds = objects
        .filter((candidate) => ids.has(candidate.id))
        .map((object) => object.id);
      if (objectIds.length === 0) {
        return Promise.resolve();
      }
      const gameId = activeGame.id;
      const gameDrain = switchDrains.current.get(gameId) ?? {
        pendingTargets: new Map<string, { enable: boolean; revision: number }>(),
        promise: null,
      };
      switchDrains.current.set(gameId, gameDrain);
      const revision = nextWorkspaceIntentRevision();
      setObjectBulkPendingDesired(gameId, objectIds, enable, revision);
      for (const id of objectIds) {
        gameDrain.pendingTargets.set(id, { enable, revision });
      }
      if (gameDrain.promise) {
        admitWorkspaceIntentOverride(
          gameId,
          objectIds.map((id) => ({ kind: 'object_id', value: id })),
          revision,
        );
        return gameDrain.promise;
      }

      setPendingSwitchGames((current) => new Set(current).add(gameId));
      const drain = async () => {
        try {
          while (gameDrain.pendingTargets.size > 0) {
            const next = gameDrain.pendingTargets.values().next().value;
            if (!next) {
              break;
            }
            const batchIds: string[] = [];
            for (const [id, desired] of gameDrain.pendingTargets) {
              if (desired.enable === next.enable && desired.revision === next.revision) {
                batchIds.push(id);
                gameDrain.pendingTargets.delete(id);
              }
            }
            let result: Awaited<ReturnType<typeof executeWorkspaceObjectBulkSwitch>>;
            try {
              result = await executeWorkspaceObjectBulkSwitch(
                gameId,
                batchIds,
                next.enable,
                next.revision,
              );
            } catch (error) {
              clearObjectBulkPendingDesired(gameId, batchIds, next.revision);
              throw error;
            }
            if (!result || useAppStore.getState().activeGameId !== gameId) {
              clearObjectBulkPendingDesired(gameId, batchIds, next.revision);
              continue;
            }

            const changedCount = result.changed_object_ids.length;
            if (changedCount === 0) {
              clearObjectBulkPendingDesired(gameId, batchIds, next.revision);
              continue;
            }
            const settled = applyWorkspaceSwitchEffects(queryClient, result, 'objectSwitch', {
              gameId,
            });
            const clearDesired = () =>
              clearObjectBulkPendingDesired(gameId, batchIds, next.revision);
            void settled.finally(clearDesired);
            const superseded = batchIds.some((id) => gameDrain.pendingTargets.has(id));
            if (superseded) {
              continue;
            }
            const single = changedCount === 1;
            toast.success(
              t(
                next.enable
                  ? single
                    ? 'objects:toasts.enabled_one'
                    : 'objects:toasts.enabled_other'
                  : single
                    ? 'objects:toasts.disabled_one'
                    : 'objects:toasts.disabled_other',
                { count: changedCount },
              ),
            );
          }
        } finally {
          for (const [id, pending] of gameDrain.pendingTargets) {
            clearObjectBulkPendingDesired(gameId, [id], pending.revision);
          }
          gameDrain.pendingTargets.clear();
          gameDrain.promise = null;
          switchDrains.current.delete(gameId);
          setPendingSwitchGames((current) => {
            const next = new Set(current);
            next.delete(gameId);
            return next;
          });
        }
      };
      const promise = drain();
      gameDrain.promise = promise;
      return promise;
    },
    [activeGame, objects, queryClient, t],
  );

  const handleBulkEnable = useCallback(
    (ids: Set<string>) => runBulkSwitch(ids, true),
    [runBulkSwitch],
  );

  const handleBulkDisable = useCallback(
    (ids: Set<string>) => runBulkSwitch(ids, false),
    [runBulkSwitch],
  );

  return {
    isBulkSwitchPending,
    handleBulkEnable,
    handleBulkDisable,
  };
}
