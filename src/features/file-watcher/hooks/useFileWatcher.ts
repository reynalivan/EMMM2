import { useCallback, useEffect, useRef } from 'react';
import { listen } from '@tauri-apps/api/event';
import { QueryClient } from '@tanstack/react-query';
import i18next from 'i18next';
import { useAppStore } from '@/app/store';
import type { GameConfig } from '@/entities/game';
import {
  commands,
  type DiskReconcileReason,
  type DiskReconcileResult,
} from '../../../shared/api/tauri/bindings';
import { formatAppError } from '../../../shared/lib/appError';
import { canonicalPathKey } from '@/shared/lib/pathKey';
import { toast } from '@/shared/ui/toast';
import { useDiskReconcileProgress } from '../utils/reconcileProgress';
import {
  clearWatcherErrorDedupe,
  isDuplicateWatcherError,
  type WatchErrorPayload,
} from '../utils/watcherError';

import {
  applyDiskReconcileResult,
  isSameRefreshContext,
  isSameRefreshTarget,
  refreshContextFor,
  type DiskReconcileRefreshContext,
  type QueuedDiskReconcileRefresh,
} from './diskReconcileRefreshHelpers';

export { applyDiskReconcileResult };

const WINDOW_REFOCUS_MIN_BLUR_MS = 750;

export function useDiskReconcileCoordinator(
  activeGame: GameConfig | null,
  queryClient: QueryClient,
) {
  const workspaceView = useAppStore((state) => state.workspaceView);
  const gameActivation = useAppStore((state) =>
    activeGame?.id ? state.gameActivationByGame?.[activeGame.id] : undefined,
  );
  const markDiskReconcilePending = useAppStore((state) => state.markDiskReconcilePending);
  const setDiskReconcileProgress = useAppStore((state) => state.setDiskReconcileProgress);
  const inFlightRef = useRef<QueuedDiskReconcileRefresh | null>(null);
  const queuedRefreshRef = useRef<QueuedDiskReconcileRefresh | null>(null);
  const retryRefreshRef = useRef<
    ((reason: DiskReconcileReason, forceFull: boolean) => Promise<void>) | null
  >(null);
  const lastModsViewSyncKeyRef = useRef<string | null>(null);
  const hydratedModsViewByGameRef = useRef<Record<string, boolean>>({});
  const requiresFullReconcileByGameRef = useRef<Record<string, boolean>>({});
  const watcherFailureEpochByGameRef = useRef<Record<string, number>>({});
  const lastWindowBlurAtRef = useRef<number>(0);
  const activeGameRef = useRef<GameConfig | null>(activeGame);
  const workspaceViewRef = useRef(workspaceView);
  const contextGenerationRef = useRef(0);
  const activeContextRef = useRef<DiskReconcileRefreshContext | null>(null);
  const isMountedRef = useRef(true);

  useDiskReconcileProgress(activeGame?.id ?? null);

  useEffect(() => {
    activeGameRef.current = activeGame;
    workspaceViewRef.current = workspaceView;
  }, [activeGame, workspaceView]);

  useEffect(() => {
    const previous = activeContextRef.current;
    const candidate = refreshContextFor(activeGame, contextGenerationRef.current);
    if (!isSameRefreshTarget(previous, candidate)) {
      contextGenerationRef.current += 1;
      if (previous && candidate && previous.gameId === candidate.gameId) {
        hydratedModsViewByGameRef.current[previous.gameId] = false;
        requiresFullReconcileByGameRef.current[previous.gameId] = true;
      }
    }
    const next = refreshContextFor(activeGame, contextGenerationRef.current);
    activeContextRef.current = next;

    const queued = queuedRefreshRef.current;
    if (queued && !isSameRefreshContext(queued, next)) {
      queuedRefreshRef.current = null;
    }
  }, [activeGame, activeGame?.id, activeGame?.mod_path]);

  useEffect(() => {
    isMountedRef.current = true;
    return () => {
      isMountedRef.current = false;
      queuedRefreshRef.current = null;
    };
  }, []);

  const markGameHydrated = useCallback((gameId: string) => {
    hydratedModsViewByGameRef.current[gameId] = true;
    requiresFullReconcileByGameRef.current[gameId] = false;
    lastWindowBlurAtRef.current = 0;
    clearWatcherErrorDedupe(gameId);
  }, []);

  const recordReconcileOutcome = useCallback(
    (result: DiskReconcileResult, startedAtWatcherFailureEpoch?: number) => {
      if (result.status === 'Applied' || result.status === 'AppliedWithFolderConflicts') {
        const currentFailureEpoch = watcherFailureEpochByGameRef.current[result.game_id] ?? 0;
        if (
          (startedAtWatcherFailureEpoch !== undefined &&
            startedAtWatcherFailureEpoch !== currentFailureEpoch) ||
          (startedAtWatcherFailureEpoch === undefined &&
            requiresFullReconcileByGameRef.current[result.game_id])
        ) {
          hydratedModsViewByGameRef.current[result.game_id] = false;
          requiresFullReconcileByGameRef.current[result.game_id] = true;
          markDiskReconcilePending(result.game_id, true);
          return;
        }
        markGameHydrated(result.game_id);
        return;
      }

      hydratedModsViewByGameRef.current[result.game_id] = false;
      requiresFullReconcileByGameRef.current[result.game_id] = true;
    },
    [markDiskReconcilePending, markGameHydrated],
  );

  useEffect(() => {
    if (
      activeGame?.id &&
      gameActivation?.phase === 'ready' &&
      gameActivation.reconcile_revision !== null
    ) {
      markGameHydrated(activeGame.id);
    }
  }, [activeGame?.id, gameActivation?.phase, gameActivation?.reconcile_revision, markGameHydrated]);

  const shouldSync = useCallback(
    (gameId: string, fullRepairRequired: boolean) =>
      fullRepairRequired || (useAppStore.getState().diskReconcileByGame[gameId]?.pending ?? false),
    [],
  );

  const runRefresh = useCallback(
    async (reason: DiskReconcileReason, forceFull: boolean) => {
      const context = activeContextRef.current;
      if (!context || !isMountedRef.current) {
        return;
      }

      const requestedRefresh: QueuedDiskReconcileRefresh = {
        ...context,
        reason,
        forceFull,
      };
      if (inFlightRef.current !== null) {
        const queued = queuedRefreshRef.current;
        queuedRefreshRef.current =
          queued && isSameRefreshContext(queued, requestedRefresh)
            ? {
                ...requestedRefresh,
                forceFull: requestedRefresh.forceFull || queued.forceFull,
              }
            : requestedRefresh;
        return;
      }

      let nextRefresh: QueuedDiskReconcileRefresh | null = requestedRefresh;

      while (nextRefresh && isMountedRef.current) {
        const currentRefresh = nextRefresh;
        if (!isSameRefreshContext(currentRefresh, activeContextRef.current)) {
          const queued = queuedRefreshRef.current;
          queuedRefreshRef.current = null;
          nextRefresh =
            queued && isSameRefreshContext(queued, activeContextRef.current) ? queued : null;
          continue;
        }

        const fullRepairRequired =
          currentRefresh.forceFull ||
          (requiresFullReconcileByGameRef.current[currentRefresh.gameId] ?? false) ||
          !hydratedModsViewByGameRef.current[currentRefresh.gameId];
        const isViewAuthorityCheck =
          currentRefresh.reason === 'ModsViewEntered' ||
          currentRefresh.reason === 'WindowRefocused';
        const needsSync = shouldSync(currentRefresh.gameId, fullRepairRequired);
        const silentAuthorityCheck = isViewAuthorityCheck && !needsSync;
        if (!needsSync && !silentAuthorityCheck) {
          const queued = queuedRefreshRef.current;
          queuedRefreshRef.current = null;
          nextRefresh =
            queued && isSameRefreshContext(queued, activeContextRef.current) ? queued : null;
          continue;
        }

        inFlightRef.current = currentRefresh;
        if (!silentAuthorityCheck) {
          markDiskReconcilePending(currentRefresh.gameId, true);
        }
        const startedAtWatcherFailureEpoch =
          watcherFailureEpochByGameRef.current[currentRefresh.gameId] ?? 0;

        try {
          // Disk Reconcile only. This path must never trigger the Deep Match Scanner.
          const result = await commands.reconcileDiskStateCmd(
            currentRefresh.gameId,
            currentRefresh.reason,
            null,
            fullRepairRequired,
          );
          if (!isMountedRef.current) {
            return;
          }

          const appliesToActiveContext = isSameRefreshContext(
            currentRefresh,
            activeContextRef.current,
          );
          const currentGame = activeGameRef.current;
          const activeGameForResult =
            appliesToActiveContext &&
            currentGame?.id === currentRefresh.gameId &&
            canonicalPathKey(currentGame.mod_path) === currentRefresh.modsPathKey
              ? currentGame
              : null;
          if (
            appliesToActiveContext ||
            activeContextRef.current?.gameId !== currentRefresh.gameId
          ) {
            const applied = applyDiskReconcileResult(
              result,
              queryClient,
              activeGameForResult,
              appliesToActiveContext && workspaceViewRef.current === 'mods',
              result.game_id === currentRefresh.gameId ? currentRefresh.modsPathKey : undefined,
            );
            if (applied) {
              recordReconcileOutcome(result, startedAtWatcherFailureEpoch);
            } else if (
              !silentAuthorityCheck &&
              result.reconcile_revision ===
                useAppStore.getState().diskReconcileByGame[result.game_id]?.revision &&
              (result.status === 'Applied' || result.status === 'AppliedWithFolderConflicts') &&
              startedAtWatcherFailureEpoch ===
                (watcherFailureEpochByGameRef.current[result.game_id] ?? 0)
            ) {
              markGameHydrated(result.game_id);
              markDiskReconcilePending(result.game_id, false);
            }
          }
        } catch (error) {
          console.error('[DiskReconcile] Refresh failed:', error);
          requiresFullReconcileByGameRef.current[currentRefresh.gameId] = true;
          setDiskReconcileProgress(currentRefresh.gameId, null);
          markDiskReconcilePending(currentRefresh.gameId, true);
          if (
            isMountedRef.current &&
            isSameRefreshContext(currentRefresh, activeContextRef.current)
          ) {
            toast.upsert(
              `disk-sync-failed:${currentRefresh.gameId}`,
              'warning',
              i18next.t('grid:banners.disk_sync_failed', { error: formatAppError(error) }),
              6000,
              {
                label: i18next.t('common:actions.retry'),
                onClick: () => {
                  void retryRefreshRef.current?.('ManualRepair', true);
                },
              },
            );
          }
        } finally {
          inFlightRef.current = null;
          const queued = queuedRefreshRef.current;
          queuedRefreshRef.current = null;
          nextRefresh =
            isMountedRef.current && queued && isSameRefreshContext(queued, activeContextRef.current)
              ? queued
              : null;
        }
      }
    },
    [
      markDiskReconcilePending,
      markGameHydrated,
      queryClient,
      recordReconcileOutcome,
      setDiskReconcileProgress,
      shouldSync,
    ],
  );

  useEffect(() => {
    retryRefreshRef.current = runRefresh;
  }, [runRefresh]);

  useEffect(() => {
    const currentGameId = activeGame?.id ?? null;
    const modsPathKey = canonicalPathKey(activeGame?.mod_path);
    const syncKey =
      currentGameId && modsPathKey ? `${workspaceView}:${currentGameId}:${modsPathKey}` : null;

    if (!currentGameId || workspaceView !== 'mods') {
      lastModsViewSyncKeyRef.current = syncKey;
      return;
    }

    if (
      gameActivation?.phase === 'syncing' ||
      gameActivation?.phase === 'source_unavailable' ||
      gameActivation?.phase === 'failed'
    ) {
      lastModsViewSyncKeyRef.current = null;
      return;
    }

    const previousKey = lastModsViewSyncKeyRef.current;
    lastModsViewSyncKeyRef.current = syncKey;
    if (previousKey === syncKey) {
      return;
    }

    const requiresFull = requiresFullReconcileByGameRef.current[currentGameId] ?? false;
    const isHydrated = hydratedModsViewByGameRef.current[currentGameId] ?? false;
    void runRefresh('ModsViewEntered', requiresFull || !isHydrated);
  }, [activeGame?.id, activeGame?.mod_path, gameActivation?.phase, runRefresh, workspaceView]);

  useEffect(() => {
    if (!activeGame?.id) {
      return;
    }

    let effectActive = true;
    let startupResultsDrained = false;
    const eventsDuringStartupDrain: DiskReconcileResult[] = [];
    const registeredContext = activeContextRef.current;
    const applyResult = (result: DiskReconcileResult) => {
      const currentContext = activeContextRef.current;
      const appliesToActiveContext = isSameRefreshContext(registeredContext, currentContext);
      if (!appliesToActiveContext && currentContext?.gameId === result.game_id) {
        return;
      }
      const currentGame = appliesToActiveContext ? activeGameRef.current : null;
      if (
        applyDiskReconcileResult(
          result,
          queryClient,
          currentGame,
          appliesToActiveContext && workspaceViewRef.current === 'mods',
          registeredContext?.modsPathKey,
        )
      ) {
        recordReconcileOutcome(result);
        if (
          effectActive &&
          isMountedRef.current &&
          appliesToActiveContext &&
          (result.status === 'Applied' || result.status === 'AppliedWithFolderConflicts') &&
          requiresFullReconcileByGameRef.current[result.game_id] &&
          !isSameRefreshContext(inFlightRef.current, currentContext)
        ) {
          void runRefresh('WatcherBatch', true);
        }
      }
    };
    const unlistenPromise = listen<DiskReconcileResult>('disk_reconcile:result', (event) => {
      if (event.payload.game_id !== activeGame.id) {
        return;
      }

      if (!startupResultsDrained) {
        eventsDuringStartupDrain.push(event.payload);
        return;
      }
      applyResult(event.payload);
    });
    void unlistenPromise
      .then((unlisten) => {
        if (!effectActive) {
          unlisten();
          return;
        }
        const startupResults = useAppStore
          .getState()
          .takeStartupDiskReconcileResults(activeGame.id);
        const resultsByRevision = new Map<number, DiskReconcileResult>();
        for (const result of [...startupResults, ...eventsDuringStartupDrain]) {
          resultsByRevision.set(result.reconcile_revision, result);
        }
        startupResultsDrained = true;
        for (const result of [...resultsByRevision.values()].sort(
          (left, right) => left.reconcile_revision - right.reconcile_revision,
        )) {
          applyResult(result);
        }
      })
      .catch((error: unknown) => {
        console.error('Failed to register disk reconcile listener', error);
      });

    return () => {
      effectActive = false;
      void unlistenPromise
        .then((unlisten) => unlisten())
        .catch((error: unknown) => {
          console.error('Failed to remove disk reconcile listener', error);
        });
    };
  }, [activeGame?.id, activeGame?.mod_path, queryClient, recordReconcileOutcome, runRefresh]);

  useEffect(() => {
    if (!activeGame?.id) {
      return;
    }

    let effectActive = true;
    const gameId = activeGame.id;
    const registeredContext = activeContextRef.current;
    const unlistenPromise = listen<WatchErrorPayload>('mod_watch:event', (event) => {
      if (!effectActive || event.payload.type !== 'Error' || event.payload.game_id !== gameId) {
        return;
      }
      if (
        activeContextRef.current?.gameId === gameId &&
        !isSameRefreshContext(registeredContext, activeContextRef.current)
      ) {
        return;
      }

      console.error('[Watcher] error:', event.payload.error, event.payload.path);
      const now = Date.now();
      watcherFailureEpochByGameRef.current[gameId] =
        (watcherFailureEpochByGameRef.current[gameId] ?? 0) + 1;
      requiresFullReconcileByGameRef.current[gameId] = true;
      markDiskReconcilePending(gameId, true);
      if (activeContextRef.current?.gameId === gameId) {
        void runRefresh('WatcherBatch', true);
      }
      if (isDuplicateWatcherError(event.payload, now)) {
        return;
      }
      toast.warning(i18next.t('common:watcher.error', { error: event.payload.error }));
    }).catch((error: unknown) => {
      console.error('Failed to register mod watch listener', error);
      return undefined;
    });

    return () => {
      effectActive = false;
      void unlistenPromise
        .then((unlisten) => unlisten?.())
        .catch((error: unknown) => {
          console.error('Failed to remove mod watch listener', error);
        });
    };
  }, [activeGame?.id, activeGame?.mod_path, markDiskReconcilePending, runRefresh]);

  useEffect(() => {
    if (!activeGame?.id) {
      return;
    }

    let effectActive = true;
    const registeredContext = activeContextRef.current;
    const unlistenFocusPromise = listen('tauri://focus', () => {
      if (
        !effectActive ||
        workspaceViewRef.current !== 'mods' ||
        !isSameRefreshContext(registeredContext, activeContextRef.current)
      ) {
        return;
      }

      const gameId = registeredContext?.gameId;
      if (!gameId) {
        return;
      }
      const pending = useAppStore.getState().diskReconcileByGame[gameId]?.pending ?? false;
      const requiresFull = requiresFullReconcileByGameRef.current[gameId] ?? false;
      const isHydrated = hydratedModsViewByGameRef.current[gameId] ?? false;
      const lastBlurAt = lastWindowBlurAtRef.current;
      const blurElapsed = lastBlurAt > 0 ? Date.now() - lastBlurAt : Number.POSITIVE_INFINITY;
      if (!pending && !requiresFull && isHydrated && blurElapsed < WINDOW_REFOCUS_MIN_BLUR_MS) {
        return;
      }

      void runRefresh('WindowRefocused', requiresFull);
    }).catch((error: unknown) => {
      console.error('Failed to register focus listener', error);
      return undefined;
    });
    const unlistenBlurPromise = listen('tauri://blur', () => {
      if (!effectActive) return;
      lastWindowBlurAtRef.current = Date.now();
    }).catch((error: unknown) => {
      console.error('Failed to register blur listener', error);
      return undefined;
    });

    return () => {
      effectActive = false;
      void unlistenFocusPromise
        .then((unlisten) => unlisten?.())
        .catch((error: unknown) => {
          console.error('Failed to remove focus listener', error);
        });
      void unlistenBlurPromise
        .then((unlisten) => unlisten?.())
        .catch((error: unknown) => {
          console.error('Failed to remove blur listener', error);
        });
    };
  }, [activeGame?.id, activeGame?.mod_path, runRefresh]);
}
