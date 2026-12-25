import { useQuery, useQueryClient } from '@tanstack/react-query';
import { listen } from '@tauri-apps/api/event';
import { open as openDialog } from '@tauri-apps/plugin-dialog';
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import type { Dispatch, SetStateAction } from 'react';
import { useTranslation } from 'react-i18next';
import { formatAppError } from '../../shared/lib/appError';
import { commands } from '../../shared/api/tauri/bindings';
import { isDemoMode } from '@/shared/lib/appMode';
import { runtimeQueryKeys } from '@/shared/lib/queryRefresh';
import { useAppStore } from '@/app/store';
import { toast } from '@/shared/ui/toast';
import { openImportBatchWizard } from '@/features/import-batches';
import { openProcessedDestinationInApp } from './navigation';
import type { ModInboxSnapshot, ProcessedModInboxDestination } from './types';

const WATCHER_REFRESH_DEBOUNCE_MS = 600;
const VIRTUAL_LIST_THRESHOLD = 80;

// The native watcher is shared, so startup and cleanup must stay ordered across page mounts.
let watcherTransition = Promise.resolve();

interface InboxRefreshSlot {
  pending: boolean;
  promise: Promise<ModInboxSnapshot>;
}

export function useModInboxPage() {
  const { t } = useTranslation('mod_inbox');
  const queryClient = useQueryClient();
  const activeGameId = useAppStore((state) => state.activeGameId);
  const [prevGameId, setPrevGameId] = useState(activeGameId);
  const [activeTab, setActiveTab] = useState<'ready' | 'processed'>('ready');
  const [readySelection, setReadySelection] = useState<Set<string>>(() => new Set());
  const [processedSelection, setProcessedSelection] = useState<Set<string>>(() => new Set());
  const [busyAction, setBusyAction] = useState<string | null>(null);
  const [confirmDelete, setConfirmDelete] = useState(false);

  const busyActionRef = useRef<string | null>(null);
  const refreshSlots = useRef(new Map<string, InboxRefreshSlot>());
  const watcherRefreshTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const readyScrollOffset = useRef(0);
  const processedScrollOffset = useRef(0);
  const readySelectionScope = useRef<string | null>(null);
  const viewGeneration = useRef(0);
  const watcherErrorPrefix = t('watcher_failed', { error: '' });
  const watcherErrorPrefixRef = useRef(watcherErrorPrefix);

  useEffect(() => {
    watcherErrorPrefixRef.current = watcherErrorPrefix;
  }, [watcherErrorPrefix]);

  if (prevGameId !== activeGameId) {
    setPrevGameId(activeGameId);
    setReadySelection(new Set());
    setProcessedSelection(new Set());
    setConfirmDelete(false);
    setBusyAction(null);
  }

  useLayoutEffect(() => {
    readySelectionScope.current = null;
    busyActionRef.current = null;
    return () => {
      viewGeneration.current += 1;
    };
  }, [activeGameId]);

  const syncReadySelection = useCallback((next: ModInboxSnapshot) => {
    if (next.rootState !== 'ready') {
      readySelectionScope.current = null;
      setReadySelection(new Set());
      return;
    }

    const scope = `${next.gameId}:${next.rootPath}`;
    const selectableEntryKeys = new Set(
      next.readyEntries.filter((entry) => !entry.pendingBatchId).map((entry) => entry.entryKey),
    );
    const selectAll = readySelectionScope.current !== scope;
    readySelectionScope.current = scope;
    setReadySelection((current) => {
      if (selectAll) return selectableEntryKeys;
      return new Set([...current].filter((entryKey) => selectableEntryKeys.has(entryKey)));
    });
  }, []);

  const fetchInboxCoalesced = useCallback(
    (requestedGameId: string): Promise<ModInboxSnapshot> => {
      const existingSlot = refreshSlots.current.get(requestedGameId);
      if (existingSlot) {
        existingSlot.pending = true;
        return existingSlot.promise;
      }

      const slot: InboxRefreshSlot = {
        pending: false,
        promise: Promise.resolve(undefined as unknown as ModInboxSnapshot),
      };
      refreshSlots.current.set(requestedGameId, slot);

      const run = async (): Promise<ModInboxSnapshot> => {
        let latest!: ModInboxSnapshot;
        do {
          slot.pending = false;
          latest = await commands.getModInbox(requestedGameId);
          if (useAppStore.getState().activeGameId === requestedGameId) {
            syncReadySelection(latest);
          }
        } while (slot.pending);
        return latest;
      };

      slot.promise = run().finally(() => {
        if (refreshSlots.current.get(requestedGameId) === slot) {
          refreshSlots.current.delete(requestedGameId);
        }
      });
      return slot.promise;
    },
    [syncReadySelection],
  );

  const queryKey = useMemo(
    () => [...runtimeQueryKeys.modInbox, activeGameId] as const,
    [activeGameId],
  );

  const inboxQuery = useQuery({
    queryKey,
    queryFn: () => fetchInboxCoalesced(activeGameId!),
    enabled: Boolean(activeGameId),
    staleTime: 0,
  });

  const snapshot =
    inboxQuery.data && inboxQuery.data.gameId === activeGameId ? inboxQuery.data : null;
  const loading = inboxQuery.isFetching;
  const error = !snapshot && inboxQuery.isError ? formatAppError(inboxQuery.error) : null;
  const lastToastedRefetchErrorAt = useRef<number>(0);

  useEffect(() => {
    if (!snapshot || !inboxQuery.isError || inboxQuery.errorUpdatedAt === 0) return;
    if (lastToastedRefetchErrorAt.current === inboxQuery.errorUpdatedAt) return;
    lastToastedRefetchErrorAt.current = inboxQuery.errorUpdatedAt;
    toast.error(t('errors.load', { error: formatAppError(inboxQuery.error) }));
  }, [inboxQuery.error, inboxQuery.errorUpdatedAt, inboxQuery.isError, snapshot, t]);

  const refresh = useCallback(async () => {
    if (!activeGameId) {
      refreshSlots.current.clear();
      return;
    }
    const existingSlot = refreshSlots.current.get(activeGameId);
    if (existingSlot) {
      existingSlot.pending = true;
      await existingSlot.promise.catch(() => undefined);
      return;
    }
    await queryClient.refetchQueries({
      queryKey: [...runtimeQueryKeys.modInbox, activeGameId],
      exact: true,
    });
  }, [activeGameId, queryClient]);

  const scheduleWatcherRefresh = useCallback(() => {
    if (watcherRefreshTimer.current !== null) {
      clearTimeout(watcherRefreshTimer.current);
    }
    watcherRefreshTimer.current = setTimeout(() => {
      watcherRefreshTimer.current = null;
      void refresh();
    }, WATCHER_REFRESH_DEBOUNCE_MS);
  }, [refresh]);

  useEffect(() => {
    if (!activeGameId || isDemoMode) return;

    let disposed = false;
    const unlistenPromise = listen<{ gameId?: string; error?: string | null }>(
      'mod-inbox://changed',
      (event) => {
        if (event.payload?.gameId && event.payload.gameId !== activeGameId) {
          return;
        }
        if (event.payload?.error) {
          toast.error(event.payload.error);
        }
        scheduleWatcherRefresh();
      },
    )
      .then((unlisten) => {
        if (disposed) {
          unlisten();
        }
        return unlisten;
      })
      .catch((cause) => {
        console.warn('Could not subscribe to Mod Inbox watcher events', cause);
        return undefined;
      });

    return () => {
      disposed = true;
      if (watcherRefreshTimer.current !== null) {
        clearTimeout(watcherRefreshTimer.current);
        watcherRefreshTimer.current = null;
      }
      void unlistenPromise.then((unlisten) => unlisten?.());
    };
  }, [activeGameId, scheduleWatcherRefresh]);

  useEffect(() => {
    readyScrollOffset.current = 0;
    processedScrollOffset.current = 0;
  }, [activeGameId]);

  const inboxWatcherRoot =
    snapshot?.gameId === activeGameId && snapshot.rootState === 'ready' ? snapshot.rootPath : null;

  useEffect(() => {
    if (isDemoMode || !activeGameId || !inboxWatcherRoot) {
      return;
    }

    let disposed = false;
    watcherTransition = watcherTransition.then(async () => {
      if (disposed) return;
      try {
        await commands.startModInboxWatcher(activeGameId);
      } catch (cause) {
        if (!disposed) {
          toast.warning(`${watcherErrorPrefixRef.current}${formatAppError(cause)}`);
        }
      }
    });
    return () => {
      disposed = true;
      watcherTransition = watcherTransition.then(async () => {
        try {
          await commands.stopModInboxWatcher(activeGameId, inboxWatcherRoot);
        } catch (cause) {
          console.warn('Could not stop Mod Inbox watcher', cause);
        }
      });
    };
  }, [activeGameId, inboxWatcherRoot]);

  const selectableReadyEntries = useMemo(
    () => snapshot?.readyEntries.filter((entry) => !entry.pendingBatchId) ?? [],
    [snapshot?.readyEntries],
  );
  const retainedProcessedSources = useMemo(
    () =>
      snapshot?.processedSources.filter(
        (source) => Boolean(source.processedPath) && !source.sourceDeletedAt,
      ) ?? [],
    [snapshot?.processedSources],
  );

  const activeReadySelection = useMemo(() => {
    const valid = new Set(selectableReadyEntries.map((entry) => entry.entryKey));
    return new Set([...readySelection].filter((entryKey) => valid.has(entryKey)));
  }, [readySelection, selectableReadyEntries]);

  const activeProcessedSelection = useMemo(() => {
    const valid = new Set(retainedProcessedSources.map((source) => source.sourceId));
    return new Set([...processedSelection].filter((sourceId) => valid.has(sourceId)));
  }, [processedSelection, retainedProcessedSources]);

  const readyUsesVirtualList = (snapshot?.readyEntries.length ?? 0) > VIRTUAL_LIST_THRESHOLD;
  const processedUsesVirtualList =
    (snapshot?.processedSources.length ?? 0) > VIRTUAL_LIST_THRESHOLD;
  const activeTabUsesVirtualList =
    (activeTab === 'ready' && readyUsesVirtualList) ||
    (activeTab === 'processed' && processedUsesVirtualList);
  const saveReadyScrollOffset = useCallback((offset: number) => {
    readyScrollOffset.current = offset;
  }, []);
  const saveProcessedScrollOffset = useCallback((offset: number) => {
    processedScrollOffset.current = offset;
  }, []);
  const getReadyScrollOffset = useCallback(() => readyScrollOffset.current, []);
  const getProcessedScrollOffset = useCallback(() => processedScrollOffset.current, []);

  const allReadySelected =
    selectableReadyEntries.length > 0 &&
    selectableReadyEntries.every((entry) => activeReadySelection.has(entry.entryKey));
  const allProcessedSelected =
    retainedProcessedSources.length > 0 &&
    retainedProcessedSources.every((source) => activeProcessedSelection.has(source.sourceId));

  const toggleSelection = (id: string, setSelected: Dispatch<SetStateAction<Set<string>>>) => {
    setSelected((current) => {
      const next = new Set(current);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const setInboxData = useCallback(
    (gameId: string, nextSnapshot: ModInboxSnapshot) => {
      queryClient.setQueryData([...runtimeQueryKeys.modInbox, gameId], nextSnapshot);
    },
    [queryClient],
  );

  const runGuardedAction = async (
    actionName: string,
    errorKey: string,
    task: (gameId: string, isCurrentView: () => boolean) => Promise<void>,
  ) => {
    if (!activeGameId || busyActionRef.current) return;
    const requestedGeneration = viewGeneration.current;
    const gameId = activeGameId;
    const isCurrentView = () =>
      viewGeneration.current === requestedGeneration &&
      useAppStore.getState().activeGameId === gameId;

    busyActionRef.current = actionName;
    setBusyAction(actionName);
    try {
      await task(gameId, isCurrentView);
    } catch (cause) {
      if (isCurrentView()) {
        toast.error(t(errorKey, { error: formatAppError(cause) }));
      }
    } finally {
      if (isCurrentView()) {
        busyActionRef.current = null;
        setBusyAction(null);
      }
    }
  };

  const createFolder = () =>
    runGuardedAction('create-folder', 'errors.create_folder', async (gameId, isCurrentView) => {
      const nextSnapshot = await commands.createModInboxFolder(gameId);
      if (!isCurrentView()) return;
      setInboxData(gameId, nextSnapshot);
      syncReadySelection(nextSnapshot);
    });

  const createBatch = () => {
    if (!snapshot) return Promise.resolve();
    const entryKeys = snapshot.readyEntries
      .filter((entry) => activeReadySelection.has(entry.entryKey) && !entry.pendingBatchId)
      .map((entry) => entry.entryKey);
    if (entryKeys.length === 0) return Promise.resolve();

    return runGuardedAction(
      'create-batch',
      'errors.create_batch',
      async (gameId, isCurrentView) => {
        const batch = await commands.createModInboxBatch({
          gameId,
          entryKeys,
        });
        if (!isCurrentView()) return;
        await refresh();
        if (!isCurrentView()) return;
        setReadySelection(new Set());
        openImportBatchWizard({ kind: 'existing', batchId: batch.id });
      },
    );
  };

  const deleteProcessedSources = () => {
    if (!snapshot) return Promise.resolve();
    const sourceIds = snapshot.processedSources
      .filter(
        (source) =>
          activeProcessedSelection.has(source.sourceId) &&
          Boolean(source.processedPath) &&
          !source.sourceDeletedAt,
      )
      .map((source) => source.sourceId);
    if (sourceIds.length === 0) return Promise.resolve();

    return runGuardedAction(
      'delete-sources',
      'errors.delete_sources',
      async (gameId, isCurrentView) => {
        const nextSnapshot = await commands.deleteProcessedModInboxSources({
          gameId,
          sourceIds,
        });
        if (!isCurrentView()) return;
        setInboxData(gameId, nextSnapshot);
        setProcessedSelection(new Set());
        setConfirmDelete(false);
      },
    );
  };

  const openInboxFolder = async () => {
    if (!activeGameId || !snapshot) return;
    try {
      await commands.openModInboxFolder(activeGameId);
    } catch (cause) {
      toast.error(t('errors.load', { error: formatAppError(cause) }));
    }
  };

  const openDestinationInApp = async (destination: ProcessedModInboxDestination) => {
    try {
      await openProcessedDestinationInApp(destination, activeGameId ?? undefined);
    } catch (cause) {
      toast.error(t('errors.open_destination', { error: formatAppError(cause) }));
    }
  };

  const openDestinationInExplorer = async (destination: ProcessedModInboxDestination) => {
    if (!activeGameId) return;
    try {
      await commands.openInExplorer(activeGameId, destination.placedPath);
    } catch (cause) {
      toast.error(t('errors.open_destination', { error: formatAppError(cause) }));
    }
  };

  const chooseInboxLocation = () =>
    runGuardedAction('choose-location', 'errors.load', async (gameId, isCurrentView) => {
      const selectedPath = await openDialog({
        directory: true,
        multiple: false,
        title: t('actions.choose_location'),
      });
      if (!isCurrentView()) return;
      if (selectedPath && typeof selectedPath === 'string') {
        await commands.setModInboxPath(gameId, selectedPath);
        if (!isCurrentView()) return;
        await refresh();
      }
    });

  return {
    activeGameId,
    snapshot,
    activeTab,
    setActiveTab,
    readySelection: activeReadySelection,
    setReadySelection,
    processedSelection: activeProcessedSelection,
    setProcessedSelection,
    busyAction,
    confirmDelete: confirmDelete && activeProcessedSelection.size > 0,
    setConfirmDelete,
    loading,
    error,
    selectableReadyEntries,
    retainedProcessedSources,
    readyUsesVirtualList,
    processedUsesVirtualList,
    activeTabUsesVirtualList,
    allReadySelected,
    allProcessedSelected,
    getReadyScrollOffset,
    getProcessedScrollOffset,
    saveReadyScrollOffset,
    saveProcessedScrollOffset,
    toggleSelection,
    refresh,
    createFolder,
    createBatch,
    deleteProcessedSources,
    openInboxFolder,
    openDestinationInApp,
    openDestinationInExplorer,
    chooseInboxLocation,
  };
}
