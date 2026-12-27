import { collectionKeys, collectionRuntimeKeys } from '@/entities/collection';
import { listen } from '@tauri-apps/api/event';
import { commands } from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { queryClient } from '@/shared/lib/queryClient';
import { refreshStartupReadModels } from '@/shared/lib/queryRefresh';
import { publishSettingsSnapshot, settingsQueryOptions } from '@/entities/settings';
import { toast } from '@/shared/ui/toast';
import type { AppSliceCreator } from './sliceTypes';
import type { DiskReconcileResult } from '@/shared/api/tauri/bindings';

import {
  activationPhaseOrder,
  activationStatusInformationScore,
  EMPTY_DISK_RECONCILE,
  ensureRuntimeStatusListeners,
  resolveStartupGameId,
  runtimePhaseOrder,
  type DiskReconcileEntry,
  type FolderConflictReport,
  type FolderConflictReportStatus,
  type GameSlice,
  type StartupActivationRequest,
} from './gameSliceHelpers';

function patchDiskReconcile(
  state: Pick<GameSlice, 'diskReconcileByGame'>,
  gameId: string,
  patch: Partial<DiskReconcileEntry>,
): Pick<GameSlice, 'diskReconcileByGame'> {
  return {
    diskReconcileByGame: {
      ...state.diskReconcileByGame,
      [gameId]: {
        ...(state.diskReconcileByGame[gameId] ?? EMPTY_DISK_RECONCILE),
        ...patch,
      },
    },
  };
}

function buildInitialReconcilePatch(
  state: GameSlice,
  gameId: string,
  report: DiskReconcileResult,
): Partial<GameSlice> {
  const revision = report.reconcile_revision;
  return {
    diskReconcileByGame: {
      ...state.diskReconcileByGame,
      [gameId]: {
        at: report.status === 'Applied' ? Date.now() : 0,
        pending: false,
        unavailable:
          report.status === 'SourceUnavailable'
            ? (report.error_message ?? 'Mods folder is unavailable')
            : null,
        progress: null,
        revision,
      },
    },
    folderConflictsByGame: {
      ...state.folderConflictsByGame,
      [gameId]: report.folder_conflicts,
    },
    folderConflictReportsByGame: {
      ...state.folderConflictReportsByGame,
      [gameId]: {
        revision,
        groups: report.folder_conflicts,
        status:
          report.status === 'AppliedWithFolderConflicts' && report.folder_conflicts.length > 0
            ? 'open'
            : 'cleared',
        reason: report.reason,
      },
    },
    renameConfirmationsByGame: {
      ...state.renameConfirmationsByGame,
      [gameId]: report.rename_confirmations,
    },
  };
}
export type {
  DiskReconcileEntry,
  FolderConflictReport,
  FolderConflictReportStatus,
  GameSlice,
} from './gameSliceHelpers';

let startupReconcileUnlisten: (() => void) | null = null;
let startupReconcileHandlerReady = false;
const startupReconcileGapResultsByGame = new Map<string, DiskReconcileResult[]>();
let activeGameRequestSequence = 0;
let storeInitialization: Promise<void> | null = null;

let startupActivationRequest: StartupActivationRequest | null = null;

function settleStartupRecovery(
  set: (state: Partial<GameSlice>) => void,
  get: () => GameSlice,
): void {
  const request = startupActivationRequest;
  if (!request || request.generation === null) return;
  const isCurrent = () =>
    request.requestSequence === activeGameRequestSequence &&
    get().activeGameId === request.gameId &&
    get().gameActivationByGame[request.gameId]?.generation === request.generation;
  const phase = get().gameActivationByGame[request.gameId]?.phase;
  if (!isCurrent() || phase === 'syncing') return;
  startupActivationRequest = null;
  set({ startupRecoveryGameId: null });
  if (phase !== 'ready') return;
  void refreshStartupReadModels(queryClient, request.gameId, isCurrent).catch((error: unknown) => {
    if (!isCurrent()) return;
    console.error('Failed to refresh startup read models', error);
    toast.error(formatAppError(error));
  });
}

function queueStartupReconcileResult(result: DiskReconcileResult): void {
  const results = startupReconcileGapResultsByGame.get(result.game_id) ?? [];
  const existingIndex = results.findIndex(
    (current) => current.reconcile_revision === result.reconcile_revision,
  );
  if (existingIndex >= 0) {
    results[existingIndex] = result;
  } else {
    results.push(result);
    results.sort((left, right) => left.reconcile_revision - right.reconcile_revision);
  }
  startupReconcileGapResultsByGame.set(result.game_id, results);
}

export const createGameSlice: AppSliceCreator<GameSlice> = (set, get) => ({
  activeGameId: null,
  requestedGameId: null,
  startupRecoveryGameId: null,
  startupStoreInitializing: false,
  autoCloseLauncher: false,

  diskReconcileByGame: {},
  folderConflictsByGame: {},
  folderConflictReportsByGame: {},
  renameConfirmationsByGame: {},
  runtimeSyncByGame: {},
  gameActivationByGame: {},

  initStore: () => {
    if (storeInitialization) return storeInitialization;
    if (
      startupActivationRequest?.generation === null &&
      startupActivationRequest.requestSequence === activeGameRequestSequence
    )
      return Promise.resolve();
    set({ startupStoreInitializing: true });
    storeInitialization = (async () => {
      const startupReportsByGame = new Map<string, DiskReconcileResult>();
      let startupInitialized = false;
      const initRequestSequence = activeGameRequestSequence;

      const listenForStartupReconcile = startupReconcileHandlerReady
        ? Promise.resolve(null)
        : listen<DiskReconcileResult>('disk_reconcile:result', (event) => {
            if (startupReconcileHandlerReady) {
              return;
            }
            if (startupInitialized) {
              queueStartupReconcileResult(event.payload);
              return;
            }

            const current = startupReportsByGame.get(event.payload.game_id);
            if (!current || event.payload.reconcile_revision > current.reconcile_revision) {
              startupReportsByGame.set(event.payload.game_id, event.payload);
            }
          }).catch((error: unknown) => {
            console.error('Failed to register startup disk reconcile listener', error);
            return null;
          });

      const [settingsResult, [runtimeListener, activationListener], unlisten] = await Promise.all([
        queryClient.fetchQuery({ ...settingsQueryOptions, staleTime: 0, retry: false }).then(
          (value) => ({ ok: true as const, value }),
          (error: unknown) => ({ ok: false as const, error }),
        ),
        ensureRuntimeStatusListeners(get),
        listenForStartupReconcile,
      ]);

      if (runtimeListener.status === 'rejected') {
        console.error('Failed to register runtime status listener', runtimeListener.reason);
      }
      if (activationListener.status === 'rejected') {
        console.error('Failed to register game activation listener', activationListener.reason);
      }
      if (unlisten) {
        if (startupReconcileHandlerReady) {
          unlisten();
        } else {
          startupReconcileUnlisten?.();
          startupReconcileUnlisten = unlisten;
        }
      }
      try {
        if (!settingsResult.ok) {
          throw settingsResult.error;
        }
        const settings = settingsResult.value;
        if (initRequestSequence !== activeGameRequestSequence) {
          startupInitialized = true;
          return;
        }
        const activeGameId = resolveStartupGameId(settings.active_game_id, settings.games);
        const needsActivation = activeGameId !== null && get().activeGameId !== activeGameId;
        publishSettingsSnapshot(queryClient, settings);
        const activeReport = activeGameId ? (startupReportsByGame.get(activeGameId) ?? null) : null;

        set((state) => ({
          ...(needsActivation
            ? { requestedGameId: activeGameId, startupRecoveryGameId: activeGameId }
            : { activeGameId }),
          startupStoreInitializing: false,
          autoCloseLauncher: settings.auto_close_launcher ?? false,
          ...(activeGameId && activeReport
            ? buildInitialReconcilePatch(state, activeGameId, activeReport)
            : {}),
        }));
        startupInitialized = true;
        if (activeGameId && needsActivation) {
          const request: StartupActivationRequest = {
            gameId: activeGameId,
            requestSequence: initRequestSequence,
            generation: null,
          };
          startupActivationRequest = request;
          const isCurrent = () =>
            startupActivationRequest === request &&
            request.requestSequence === activeGameRequestSequence;
          const activation =
            activationListener.status === 'rejected'
              ? Promise.reject(activationListener.reason)
              : commands.setActiveGame(activeGameId);
          void activation
            .then((receipt) => {
              if (!isCurrent()) return;
              request.generation = receipt.generation;
              publishSettingsSnapshot(queryClient, receipt.settings);
              set({ activeGameId, requestedGameId: null });
              get().setGameActivationStatus({
                game_id: receipt.game_id,
                generation: receipt.generation,
                phase: receipt.phase,
                reconcile_revision: null,
                runtime_sync_generation: null,
                error: null,
              });
            })
            .catch((error: unknown) => {
              if (!isCurrent()) return;
              startupActivationRequest = null;
              const currentStatus = get().gameActivationByGame[activeGameId];
              get().setGameActivationStatus({
                game_id: activeGameId,
                generation: currentStatus?.generation ?? 0,
                phase: 'failed',
                reconcile_revision: currentStatus?.reconcile_revision ?? null,
                runtime_sync_generation: null,
                error: formatAppError(error),
              });
              // The activation will not complete, so neither marker may keep pointing at it.
              set({
                startupRecoveryGameId: null,
                requestedGameId:
                  get().requestedGameId === activeGameId ? null : get().requestedGameId,
              });
              console.error('Failed to activate startup game', error);
              toast.error(formatAppError(error));
            });
        }
      } catch (err) {
        startupInitialized = true;
        console.error('Failed to init store from backend:', err);
        toast.error(formatAppError(err));
        throw err;
      }
    })().finally(() => {
      storeInitialization = null;
      if (get().startupStoreInitializing) {
        set({ startupStoreInitializing: false });
      }
    });
    return storeInitialization;
  },

  takeStartupDiskReconcileResults: (gameId) => {
    startupReconcileHandlerReady = true;
    startupReconcileUnlisten?.();
    startupReconcileUnlisten = null;
    const pending = startupReconcileGapResultsByGame.get(gameId) ?? [];
    startupReconcileGapResultsByGame.delete(gameId);
    return pending;
  },

  setActiveGameId: async (id, options) => {
    const requestSequence = ++activeGameRequestSequence;
    startupActivationRequest = null;
    set({ requestedGameId: id, startupRecoveryGameId: null });
    try {
      // An onboarding activation can reuse a just-completed scan and finish
      // almost immediately, so subscribe before requesting it.
      const [runtimeListener, activationListener] = await ensureRuntimeStatusListeners(get);
      if (runtimeListener.status === 'rejected') {
        console.error('Failed to register runtime status listener', runtimeListener.reason);
      }
      if (activationListener.status === 'rejected') {
        if (options?.requireActivationStatusListener) throw activationListener.reason;
        console.error('Failed to register game activation listener', activationListener.reason);
      }
      if (requestSequence !== activeGameRequestSequence) {
        return;
      }
      // The backend resets the per-game disk recovery gate here. Publish the
      // new active ID only afterwards so no workspace query can race ahead and
      // hydrate from a projection created before external/offline changes.
      const activation = await commands.setActiveGame(id);
      if (requestSequence !== activeGameRequestSequence) {
        return;
      }
      if (activation?.settings) publishSettingsSnapshot(queryClient, activation.settings);
      if (activation?.game_id) {
        get().setGameActivationStatus({
          game_id: activation.game_id,
          generation: activation.generation,
          phase: activation.phase,
          reconcile_revision: null,
          runtime_sync_generation: null,
          error: null,
        });
      }
      set({
        activeGameId: id,
        requestedGameId: null,
        // Reset explorer state to prevent stale paths from previous game
        explorerSubPath: undefined,
        currentPath: [],
        explorerSearchQuery: '',
        selectedObjectFolderPath: null,
        selectedModPath: null,
        gridSelection: new Set(),
        workspacePreviewDirty: false,
        workspacePreviewTransition: { kind: 'idle', pendingTarget: null },
        workspaceDialogState: { kind: 'none' },
        // Reset sidebar state to prevent stale filters from previous game
        sidebarSearchQuery: '',
        selectedObjectType: null,
        collapsedCategories: new Set(),
        objectMetaFilters: {},
        objectSortBy: 'name',
        objectStatusFilter: 'all',
        objectHasUpdatesOnly: false,
      });
      if (id && !options?.deferWorkspacePrefetch) {
        await Promise.all([
          queryClient.prefetchQuery({
            queryKey: collectionRuntimeKeys.descriptor(id),
            queryFn: () => commands.getCollectionRuntimeDescriptor(id as string),
          }),
          queryClient.prefetchQuery({
            queryKey: collectionKeys.list(id),
            queryFn: () => commands.listCollections(id as string),
          }),
        ]);
      }
    } catch (e) {
      if (requestSequence !== activeGameRequestSequence) {
        return;
      }
      set({ requestedGameId: null });
      console.error('Failed to sync active game to backend', e);
      toast.error(formatAppError(e));
      throw e;
    }
  },

  setAutoCloseLauncher: async (enabled) => {
    const previous = get().autoCloseLauncher;
    set({ autoCloseLauncher: enabled });
    try {
      await commands.setAutoCloseLauncher(enabled);
      publishSettingsSnapshot(queryClient, await commands.getSettings());
    } catch (e) {
      console.error('Failed to sync auto close launcher to backend', e);
      if (get().autoCloseLauncher === enabled) {
        set({ autoCloseLauncher: previous });
      }
      toast.error(formatAppError(e));
    }
  },

  // A successful reconcile resets volatile state while retaining its ordering revision.
  setDiskReconcileTimestamp: (gameId, timestamp) =>
    set((state) =>
      patchDiskReconcile(state, gameId, {
        at: timestamp,
        pending: false,
        unavailable: null,
        progress: null,
      }),
    ),
  setDiskReconcileProgress: (gameId, progress) =>
    set((state) =>
      patchDiskReconcile(state, gameId, {
        progress,
        pending: progress !== null,
      }),
    ),
  setDiskReconcileWarnings: (gameId, warnings) =>
    set((state) => patchDiskReconcile(state, gameId, { warnings })),
  markDiskReconcilePending: (gameId, dirty) =>
    set((state) => patchDiskReconcile(state, gameId, { pending: dirty })),
  setDiskSourceUnavailable: (gameId, message) =>
    set((state) =>
      patchDiskReconcile(state, gameId, {
        unavailable: message,
        pending: false,
        progress: null,
      }),
    ),
  setFolderConflicts: (gameId, conflicts) =>
    set((state) => ({
      folderConflictsByGame: {
        ...state.folderConflictsByGame,
        [gameId]: conflicts,
      },
    })),
  applyFolderConflictReconcileResult: (result) => {
    let applied = false;
    set((state) => {
      const diskState = state.diskReconcileByGame[result.game_id] ?? EMPTY_DISK_RECONCILE;
      if (result.reconcile_revision <= diskState.revision) {
        return state;
      }

      const currentReport = state.folderConflictReportsByGame[result.game_id];
      const hasFolderConflicts =
        result.status === 'AppliedWithFolderConflicts' && result.folder_conflicts.length > 0;
      const preserveOpenConflictReport =
        result.status === 'SourceUnavailable' && currentReport?.status === 'open';
      const verifiedNoFolderConflicts =
        result.status === 'Applied' || result.status === 'NeedsRenameConfirmation';
      let report: FolderConflictReport;
      if (preserveOpenConflictReport && currentReport) {
        report = currentReport;
      } else {
        const status: FolderConflictReportStatus = hasFolderConflicts
          ? 'open'
          : verifiedNoFolderConflicts &&
              (currentReport?.status === 'open' || currentReport?.status === 'resolvedExternally')
            ? 'resolvedExternally'
            : 'cleared';
        report = {
          revision: result.reconcile_revision,
          groups: hasFolderConflicts ? result.folder_conflicts : [],
          status,
          reason: result.reason,
        };
      }
      applied = true;
      return {
        diskReconcileByGame: {
          ...state.diskReconcileByGame,
          [result.game_id]: {
            ...diskState,
            revision: result.reconcile_revision,
          },
        },
        folderConflictsByGame: {
          ...state.folderConflictsByGame,
          [result.game_id]: report.groups,
        },
        folderConflictReportsByGame: {
          ...state.folderConflictReportsByGame,
          [result.game_id]: report,
        },
      };
    });
    return applied;
  },
  setRenameConfirmations: (gameId, groups) =>
    set((state) => ({
      renameConfirmationsByGame: {
        ...state.renameConfirmationsByGame,
        [gameId]: groups,
      },
    })),
  setRuntimeSyncStatus: (status) =>
    set((state) => {
      const current = state.runtimeSyncByGame[status.game_id];
      if (
        current &&
        (current.generation > status.generation ||
          (current.generation === status.generation &&
            runtimePhaseOrder[current.phase] > runtimePhaseOrder[status.phase]))
      ) {
        return {};
      }
      return {
        runtimeSyncByGame: {
          ...state.runtimeSyncByGame,
          [status.game_id]: status,
        },
      };
    }),
  setGameActivationStatus: (status) => {
    set((state) => {
      if (!status.game_id) {
        return {};
      }
      const current = state.gameActivationByGame[status.game_id];
      const currentPhaseOrder = current ? activationPhaseOrder[current.phase] : -1;
      const nextPhaseOrder = activationPhaseOrder[status.phase];
      const currentRevision = current?.reconcile_revision ?? null;
      const nextRevision = status.reconcile_revision;
      const newerRevision =
        nextRevision !== null && (currentRevision === null || nextRevision > currentRevision);
      const olderRevision =
        currentRevision !== null &&
        (nextRevision === null
          ? nextPhaseOrder <= currentPhaseOrder && status.phase !== 'failed'
          : nextRevision < currentRevision);
      const sameGenerationOutdated =
        olderRevision ||
        (!newerRevision &&
          !(status.phase === 'failed' && current?.phase !== 'failed') &&
          (currentPhaseOrder > nextPhaseOrder ||
            (currentPhaseOrder === nextPhaseOrder &&
              current !== undefined &&
              activationStatusInformationScore(current) >=
                activationStatusInformationScore(status))));
      if (
        current &&
        (current.generation > status.generation ||
          (current.generation === status.generation && sameGenerationOutdated))
      ) {
        return {};
      }
      return {
        gameActivationByGame: {
          ...state.gameActivationByGame,
          [status.game_id]: status,
        },
      };
    });
    settleStartupRecovery(set, get);
  },
});
