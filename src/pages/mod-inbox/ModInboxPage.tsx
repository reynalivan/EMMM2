import { ProcessedInboxSection } from './components/ProcessedInboxSection';
import { ReadyInboxSection } from './components/ReadyInboxSection';
import { listen } from '@tauri-apps/api/event';
import { open as openDialog } from '@tauri-apps/plugin-dialog';
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import type { Dispatch, SetStateAction } from 'react';
import { useTranslation } from 'react-i18next';
import { formatAppError } from '../../shared/lib/appError';
import { commands } from '../../shared/api/tauri/bindings';
import { isDemoMode } from '@/shared/lib/appMode';
import { useAppStore } from '@/app/store';
import { toast } from '@/shared/ui/toast';
import { openImportBatchWizard } from '@/features/import-batches';
import { modInboxCommands } from './api';
import {
  DeleteProcessedDialog,
  MissingInboxState,
  ModInboxHeader,
  ModInboxTabs,
  NoGameState,
} from './ModInboxChrome';
import { openProcessedDestinationInApp } from './navigation';
import type { ModInboxSnapshot, ProcessedModInboxDestination } from './types';
import {
  WorkspacePageContent,
  WorkspacePageFrame,
} from '@/shared/ui/components/layout/WorkspacePageFrame';
import WorkspacePanelSkeleton from '@/shared/ui/components/ui/WorkspacePanelSkeleton';

const WATCHER_REFRESH_DEBOUNCE_MS = 600;
const VIRTUAL_LIST_THRESHOLD = 80;

// The native watcher is shared, so startup and cleanup must stay ordered across page mounts.
let watcherTransition = Promise.resolve();

interface InboxRefreshSlot {
  pending: boolean;
  promise: Promise<void>;
}

export default function ModInboxPage() {
  const { t } = useTranslation('mod_inbox');
  const activeGameId = useAppStore((state) => state.activeGameId);
  const [snapshot, setSnapshot] = useState<ModInboxSnapshot | null>(null);
  const [activeTab, setActiveTab] = useState<'ready' | 'processed'>('ready');
  const [readySelection, setReadySelection] = useState<Set<string>>(() => new Set());
  const [processedSelection, setProcessedSelection] = useState<Set<string>>(() => new Set());
  const [busyAction, setBusyAction] = useState<string | null>(null);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const refreshSequence = useRef(0);
  const refreshSlots = useRef(new Map<string, InboxRefreshSlot>());
  const watcherRefreshTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const readyScrollOffset = useRef(0);
  const processedScrollOffset = useRef(0);
  const readySelectionScope = useRef<string | null>(null);
  const viewGeneration = useRef(0);
  const watcherErrorPrefix = t('watcher_failed', { error: '' });

  useLayoutEffect(() => {
    setBusyAction(null);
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

  const refresh = useCallback(async () => {
    if (!activeGameId) {
      refreshSequence.current += 1;
      refreshSlots.current.clear();
      setSnapshot(null);
      setLoading(false);
      setError(null);
      return;
    }

    const requestedGameId = activeGameId;
    const existingSlot = refreshSlots.current.get(requestedGameId);
    if (existingSlot) {
      existingSlot.pending = true;
      return existingSlot.promise;
    }

    const slot: InboxRefreshSlot = {
      pending: false,
      promise: Promise.resolve(),
    };
    refreshSlots.current.set(requestedGameId, slot);

    const run = async () => {
      do {
        slot.pending = false;
        const requestSequence = ++refreshSequence.current;
        setLoading(true);
        setError(null);
        try {
          const next = await modInboxCommands.getModInbox(requestedGameId);
          if (requestSequence !== refreshSequence.current) continue;
          setSnapshot(next);
          syncReadySelection(next);
        } catch (cause) {
          if (requestSequence !== refreshSequence.current) continue;
          setError(formatAppError(cause));
        } finally {
          if (requestSequence === refreshSequence.current) setLoading(false);
        }
      } while (slot.pending);
    };

    slot.promise = run().finally(() => {
      if (refreshSlots.current.get(requestedGameId) === slot) {
        refreshSlots.current.delete(requestedGameId);
      }
    });
    return slot.promise;
  }, [activeGameId, syncReadySelection]);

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
    if (!activeGameId) return;
    void refresh();
    if (isDemoMode) return;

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
      .catch(() => undefined);

    return () => {
      disposed = true;
      refreshSequence.current += 1;
      if (watcherRefreshTimer.current !== null) {
        clearTimeout(watcherRefreshTimer.current);
        watcherRefreshTimer.current = null;
      }
      void unlistenPromise.then((unlisten) => unlisten?.());
    };
  }, [activeGameId, refresh, scheduleWatcherRefresh]);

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

    watcherTransition = watcherTransition.then(async () => {
      try {
        await modInboxCommands.startModInboxWatcher(activeGameId);
      } catch (cause) {
        toast.warning(`${watcherErrorPrefix}${formatAppError(cause)}`);
      }
    });
    return () => {
      watcherTransition = watcherTransition.then(async () => {
        try {
          await modInboxCommands.stopModInboxWatcher(activeGameId, inboxWatcherRoot);
        } catch (cause) {
          console.warn('Could not stop Mod Inbox watcher', cause);
        }
      });
    };
  }, [activeGameId, inboxWatcherRoot, watcherErrorPrefix]);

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
    selectableReadyEntries.every((entry) => readySelection.has(entry.entryKey));
  const allProcessedSelected =
    retainedProcessedSources.length > 0 &&
    retainedProcessedSources.every((source) => processedSelection.has(source.sourceId));

  const toggleSelection = (id: string, setSelected: Dispatch<SetStateAction<Set<string>>>) => {
    setSelected((current) => {
      const next = new Set(current);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const createFolder = async () => {
    if (!activeGameId) return;
    setBusyAction('create-folder');
    try {
      const nextSnapshot = await modInboxCommands.createModInboxFolder(activeGameId);
      setSnapshot(nextSnapshot);
      syncReadySelection(nextSnapshot);
    } catch (cause) {
      toast.error(t('errors.create_folder', { error: formatAppError(cause) }));
    } finally {
      setBusyAction(null);
    }
  };

  const createBatch = async () => {
    if (!activeGameId || !snapshot) return;
    const entryKeys = snapshot.readyEntries
      .filter((entry) => readySelection.has(entry.entryKey) && !entry.pendingBatchId)
      .map((entry) => entry.entryKey);
    if (entryKeys.length === 0) return;

    const requestedGeneration = viewGeneration.current;
    const isCurrentView = () =>
      viewGeneration.current === requestedGeneration &&
      useAppStore.getState().activeGameId === activeGameId;

    setBusyAction('create-batch');
    try {
      const batch = await modInboxCommands.createModInboxBatch({
        gameId: activeGameId,
        entryKeys,
      });
      if (!isCurrentView()) return;
      await refresh();
      if (!isCurrentView()) return;
      setReadySelection(new Set());
      openImportBatchWizard({ kind: 'existing', batchId: batch.id });
    } catch (cause) {
      if (isCurrentView()) {
        toast.error(t('errors.create_batch', { error: formatAppError(cause) }));
      }
    } finally {
      if (isCurrentView()) setBusyAction(null);
    }
  };

  const deleteProcessedSources = async () => {
    if (!activeGameId || !snapshot) return;
    const sourceIds = snapshot.processedSources
      .filter(
        (source) =>
          processedSelection.has(source.sourceId) &&
          Boolean(source.processedPath) &&
          !source.sourceDeletedAt,
      )
      .map((source) => source.sourceId);
    if (sourceIds.length === 0) return;

    setBusyAction('delete-sources');
    try {
      setSnapshot(
        await modInboxCommands.deleteProcessedModInboxSources({
          gameId: activeGameId,
          sourceIds,
        }),
      );
      setProcessedSelection(new Set());
      setConfirmDelete(false);
    } catch (cause) {
      toast.error(t('errors.delete_sources', { error: formatAppError(cause) }));
    } finally {
      setBusyAction(null);
    }
  };

  const openDestinationInApp = async (destination: ProcessedModInboxDestination) => {
    try {
      await openProcessedDestinationInApp(destination);
    } catch (cause) {
      toast.error(t('errors.open_destination', { error: formatAppError(cause) }));
    }
  };

  const chooseInboxLocation = async () => {
    if (isDemoMode || !activeGameId) return;
    try {
      const selectedPath = await openDialog({
        directory: true,
        multiple: false,
        title: t('actions.choose_location'),
      });
      if (selectedPath && typeof selectedPath === 'string') {
        const settings = await modInboxCommands.getSettings();
        const game = settings.games.find((g) => g.id === activeGameId);
        if (game) {
          game.ready_to_move_path = selectedPath;
          await modInboxCommands.saveSettings(settings);
          await refresh();
        }
      }
    } catch (cause) {
      toast.error(t('errors.load', { error: formatAppError(cause) }));
    }
  };

  if (!activeGameId) {
    return <NoGameState />;
  }

  return (
    <WorkspacePageFrame
      context={
        snapshot ? (
          <ModInboxTabs
            activeTab={activeTab}
            readyCount={snapshot.readyEntries.length}
            processedCount={snapshot.processedSources.length}
            allSelected={activeTab === 'ready' ? allReadySelected : allProcessedSelected}
            selectionDisabled={
              activeTab === 'ready'
                ? selectableReadyEntries.length === 0
                : retainedProcessedSources.length === 0
            }
            onToggleSelectAll={() => {
              if (activeTab === 'ready') {
                setReadySelection(
                  allReadySelected
                    ? new Set()
                    : new Set(selectableReadyEntries.map((entry) => entry.entryKey)),
                );
                return;
              }
              setProcessedSelection(
                allProcessedSelected
                  ? new Set()
                  : new Set(retainedProcessedSources.map((source) => source.sourceId)),
              );
            }}
            onChange={setActiveTab}
          />
        ) : undefined
      }
    >
      <ModInboxHeader
        snapshot={snapshot}
        loading={loading}
        onSettings={() => void chooseInboxLocation()}
        onOpen={() => {
          if (snapshot) void modInboxCommands.openModInboxFolder(activeGameId);
        }}
        onRefresh={() => void refresh()}
        topBarAction={
          activeTab === 'ready' ? (
            <button
              type="button"
              className="btn btn-primary btn-sm"
              disabled={busyAction === 'create-batch' || readySelection.size === 0}
              onClick={() => void createBatch()}
            >
              {busyAction === 'create-batch' && <span className="loading loading-spinner" />}
              {busyAction === 'create-batch'
                ? t('ready.preparing_review')
                : t('ready.review_selected', { count: readySelection.size })}
            </button>
          ) : null
        }
      />

      {error ? (
        <WorkspacePageContent>
          <div className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-error/25 bg-error/8 p-4">
            <span className="text-sm">{t('errors.load', { error })}</span>
            <button
              type="button"
              className="btn btn-error btn-outline btn-sm"
              onClick={() => void refresh()}
            >
              {t('actions.retry')}
            </button>
          </div>
        </WorkspacePageContent>
      ) : !snapshot && loading ? (
        <WorkspacePageContent>
          <WorkspacePanelSkeleton variant="inbox" />
        </WorkspacePageContent>
      ) : snapshot?.rootState === 'missing' ? (
        <MissingInboxState
          rootPath={snapshot.rootPath}
          creating={busyAction === 'create-folder'}
          onCreate={() => void createFolder()}
          onChooseLocation={() => void chooseInboxLocation()}
        />
      ) : snapshot ? (
        <>
          <WorkspacePageContent
            className={
              activeTabUsesVirtualList ? 'flex h-full min-h-0 flex-col overflow-hidden' : undefined
            }
          >
            {activeTab === 'ready' ? (
              <ReadyInboxSection
                entries={snapshot.readyEntries}
                readySelection={readySelection}
                usesVirtualList={readyUsesVirtualList}
                initialOffset={getReadyScrollOffset}
                onScrollOffsetChange={saveReadyScrollOffset}
                onToggleSelection={(key) => toggleSelection(key, setReadySelection)}
                onResumeBatch={(batchId) => openImportBatchWizard({ kind: 'existing', batchId })}
              />
            ) : (
              <ProcessedInboxSection
                sources={snapshot.processedSources}
                processedSelection={processedSelection}
                usesVirtualList={processedUsesVirtualList}
                initialOffset={getProcessedScrollOffset}
                onScrollOffsetChange={saveProcessedScrollOffset}
                onToggleSelection={(sourceId) => toggleSelection(sourceId, setProcessedSelection)}
                onDeleteSelected={() => setConfirmDelete(true)}
                onOpenInApp={(destination) => void openDestinationInApp(destination)}
                onOpenInExplorer={(destination) =>
                  void commands.openInExplorer(activeGameId, destination.placedPath)
                }
              />
            )}
          </WorkspacePageContent>
        </>
      ) : null}

      {confirmDelete && (
        <DeleteProcessedDialog
          count={processedSelection.size}
          deleting={busyAction === 'delete-sources'}
          onCancel={() => setConfirmDelete(false)}
          onConfirm={() => void deleteProcessedSources()}
        />
      )}
    </WorkspacePageFrame>
  );
}
