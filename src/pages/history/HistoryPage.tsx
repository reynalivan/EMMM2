import { useCallback, useEffect, useRef, useState } from 'react';
import {
  Archive,
  ArrowRight,
  Camera,
  ChevronDown,
  FolderOpen,
  History,
  Layers,
  RefreshCw,
  RotateCcw,
} from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useQueryClient } from '@tanstack/react-query';
import { useAppStore } from '@/app/store';
import { useActiveGame } from '@/entities/game';
import { useSettings } from '@/entities/settings';
import {
  executeSafeRedo,
  executeSafeUndo,
  openRecycleBinSafe,
  refreshAfterHistoryUndo,
} from '@/features/history';
import {
  commands,
  type ActionCheckpointSummary,
  type ActionHistoryEntry,
  type ActionHistoryStep,
  type CheckpointRestoreOptions,
  type CollectionRevisionSummary,
  type HistoryCategory,
  type UndoExecutionOptions,
} from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { toast } from '@/shared/ui/toast';
import { ActivityTab } from './components/ActivityTab';
import { CheckpointsTab } from './components/CheckpointsTab';
import { RevisionsTab } from './components/RevisionsTab';
import { UndoPreviewModal } from './components/UndoPreviewModal';
import { CheckpointPreviewModal } from './components/CheckpointPreviewModal';

type HistoryTab = 'activity' | 'recovery';

const ACTIVITY_PAGE_SIZE = 200;

export default function HistoryPage() {
  const { t } = useTranslation('history');
  const queryClient = useQueryClient();
  const setWorkspaceView = useAppStore((state) => state.setWorkspaceView);
  const setSettingsTab = useAppStore((state) => state.setSettingsTab);
  const { activeGame } = useActiveGame();
  const { settings } = useSettings();
  const gameId = activeGame?.id ?? null;
  const isSafeModeActive = Boolean(gameId && settings?.safety?.runtime_safe_mode_by_game?.[gameId]);

  const [tab, setTab] = useState<HistoryTab>('activity');
  const [category, setCategory] = useState<HistoryCategory | 'all'>('all');
  const [search, setSearch] = useState('');
  const [debouncedSearch, setDebouncedSearch] = useState('');
  const [onlyUndoable, setOnlyUndoable] = useState(true);

  const [entries, setEntries] = useState<ActionHistoryEntry[]>([]);
  const [hasMore, setHasMore] = useState(false);
  const [checkpoints, setCheckpoints] = useState<ActionCheckpointSummary[]>([]);
  const [revisions, setRevisions] = useState<CollectionRevisionSummary[]>([]);
  const [loading, setLoading] = useState(false);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [undoingId, setUndoingId] = useState<string | null>(null);

  const [checkpointLabel, setCheckpointLabel] = useState('');
  const [previewUndoId, setPreviewUndoId] = useState<string | null>(null);
  const [previewCheckpointId, setPreviewCheckpointId] = useState<string | null>(null);
  const [expandedDetailId, setExpandedDetailId] = useState<string | null>(null);
  const [detailSteps, setDetailSteps] = useState<ActionHistoryStep[]>([]);
  const [detailLoading, setDetailLoading] = useState(false);

  const loadSeqRef = useRef(0);
  const detailSeqRef = useRef(0);

  useEffect(() => {
    const timer = window.setTimeout(() => setDebouncedSearch(search), 250);
    return () => window.clearTimeout(timer);
  }, [search]);

  useEffect(() => {
    loadSeqRef.current += 1;
    detailSeqRef.current += 1;
    setEntries([]);
    setHasMore(false);
    setCheckpoints([]);
    setRevisions([]);
    setExpandedDetailId(null);
    setDetailSteps([]);
    setDetailLoading(false);
    setPreviewUndoId(null);
    setPreviewCheckpointId(null);
    setLoadError(null);
  }, [gameId]);

  const loadData = useCallback(
    async (offset = 0, append = false) => {
      if (!gameId) return;
      const reqId = ++loadSeqRef.current;
      setLoading(true);
      setLoadError(null);
      try {
        if (tab === 'activity') {
          const page = await commands.listActionHistory({
            game_id: gameId,
            category: category === 'all' ? null : category,
            search: debouncedSearch.trim() || null,
            only_undoable: onlyUndoable,
            limit: ACTIVITY_PAGE_SIZE,
            offset,
          });
          if (reqId !== loadSeqRef.current) return;
          setEntries((prev) => (append ? [...prev, ...page.items] : page.items));
          setHasMore(page.has_more);
        } else {
          const [cpList, revList] = await Promise.all([
            commands.listActionCheckpoints(gameId),
            commands.listCollectionRevisions(gameId, null),
          ]);
          if (reqId !== loadSeqRef.current) return;
          setCheckpoints(cpList);
          setRevisions(revList);
        }
      } catch (err) {
        if (reqId === loadSeqRef.current) {
          const message = formatAppError(err);
          setLoadError(message);
          if (!append) {
            if (tab === 'activity') {
              setEntries([]);
              setHasMore(false);
            } else {
              setCheckpoints([]);
              setRevisions([]);
            }
          }
          toast.error(message);
        }
      } finally {
        if (reqId === loadSeqRef.current) {
          setLoading(false);
        }
      }
    },
    [gameId, tab, category, debouncedSearch, onlyUndoable],
  );

  useEffect(() => {
    void loadData(0, false);
  }, [loadData]);

  const handleOpenRecycleBin = openRecycleBinSafe;

  const refreshWorkspaceAfterMutation = async () => {
    await refreshAfterHistoryUndo(queryClient);
    await loadData(0, false);
  };

  const handleToggleDetails = async (historyId: string) => {
    if (expandedDetailId === historyId) {
      detailSeqRef.current += 1;
      setExpandedDetailId(null);
      setDetailSteps([]);
      return;
    }
    const reqId = ++detailSeqRef.current;
    setExpandedDetailId(historyId);
    setDetailLoading(true);
    try {
      const detail = await commands.getActionHistoryDetail(historyId);
      if (reqId !== detailSeqRef.current) return;
      setDetailSteps(detail.steps);
    } catch (err) {
      if (reqId !== detailSeqRef.current) return;
      setDetailSteps([]);
      toast.error(formatAppError(err));
    } finally {
      if (reqId === detailSeqRef.current) {
        setDetailLoading(false);
      }
    }
  };

  const handleConfirmUndo = async (historyId: string, options: UndoExecutionOptions) => {
    const outcome = await executeSafeUndo(queryClient, historyId, options, true);
    if (outcome.status === 'undone') {
      await loadData(0, false);
    }
  };

  // Single safe actions undo in 1 click; multi-step or flagged entries open the preview modal.
  const handleRequestUndo = async (entry: ActionHistoryEntry) => {
    if (entry.item_count !== 1) {
      setPreviewUndoId(entry.id);
      return;
    }
    setUndoingId(entry.id);
    try {
      const outcome = await executeSafeUndo(queryClient, entry.id);
      if (outcome.status === 'needs_review') {
        setPreviewUndoId(entry.id);
      } else if (outcome.status === 'undone') {
        await loadData(0, false);
      }
    } finally {
      setUndoingId(null);
    }
  };

  const handleRequestRedo = async (entry: ActionHistoryEntry) => {
    setUndoingId(entry.id);
    try {
      const outcome = await executeSafeRedo(queryClient, entry.id);
      if (outcome.status === 'needs_review') {
        toast.warning(t('activity.redo_needs_review'));
      } else if (outcome.status === 'redone') {
        await loadData(0, false);
      }
    } finally {
      setUndoingId(null);
    }
  };

  const handleCreateCheckpoint = async () => {
    if (!gameId || !checkpointLabel.trim()) return;
    try {
      const created = await commands.createManualCheckpoint(gameId, checkpointLabel.trim());
      toast.success(t('checkpoints.created', { label: created.label }));
      setCheckpointLabel('');
      await loadData(0, false);
    } catch (err) {
      toast.error(formatAppError(err));
    }
  };

  const handleConfirmCheckpointRestore = async (
    checkpointId: string,
    options: CheckpointRestoreOptions,
  ) => {
    try {
      const result = await commands.restoreActionCheckpoint(checkpointId, options);
      toast.success(
        t('checkpoints.restored', {
          toggled: result.toggled_count,
          objects: result.reverted_objects,
          collections: result.restored_collections,
        }),
      );
      result.warnings.forEach((w) => toast.warning(w));
      await refreshWorkspaceAfterMutation();
    } catch (err) {
      toast.error(formatAppError(err));
    }
  };

  const handleDeleteCheckpoint = async (id: string) => {
    try {
      await commands.deleteActionCheckpoint(id);
      toast.success(t('checkpoints.deleted'));
      await loadData(0, false);
    } catch (err) {
      toast.error(formatAppError(err));
    }
  };

  const handleToggleCheckpointPin = async (id: string, pinned: boolean) => {
    try {
      await commands.setActionCheckpointPinned(id, pinned);
      toast.success(t(pinned ? 'checkpoints.pinned_toast' : 'checkpoints.unpinned_toast'));
      await loadData(0, false);
    } catch (err) {
      toast.error(formatAppError(err));
    }
  };

  const handleRestoreRevision = async (rev: CollectionRevisionSummary) => {
    try {
      const restored = await commands.restoreCollectionRevision(rev.id);
      toast.success(t('revisions.restored', { name: restored.name }));
      await refreshWorkspaceAfterMutation();
    } catch (err) {
      toast.error(formatAppError(err));
    }
  };

  const handleSnapshotNow = async () => {
    try {
      const summary = await commands.captureDailySnapshotNowCmd();
      toast.success(t('backups.snapshot_created', { filename: summary.filename }));
    } catch (err) {
      toast.error(formatAppError(err));
    }
  };

  const handleRestoreKeyviewer = async () => {
    if (!gameId) return;
    try {
      await commands.restoreKeyviewerBackup(gameId);
      toast.success(t('backups.keyviewer_restored'));
    } catch (err) {
      toast.error(formatAppError(err));
    }
  };

  if (!gameId) {
    return (
      <div className="flex h-full items-center justify-center p-8 text-sm text-base-content/60">
        {t('activity.no_game')}
      </div>
    );
  }

  return (
    <div className="flex h-full flex-col gap-4 overflow-hidden p-4 md:p-6">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="flex items-center gap-2 text-lg font-semibold text-base-content">
            <History size={20} className="text-primary" aria-hidden="true" />
            {t('title')}
          </h1>
          <p className="text-xs text-base-content/65">{t('subtitle')}</p>
        </div>
        <div className="flex items-center gap-2">
          <button
            type="button"
            className="btn btn-ghost btn-sm gap-1.5"
            onClick={handleOpenRecycleBin}
          >
            <FolderOpen size={14} />
            {t('actions.open_recycle_bin')}
          </button>
          <button
            type="button"
            className="btn btn-ghost btn-sm btn-square"
            onClick={() => void loadData(0, false)}
            aria-label={t('actions.refresh')}
          >
            <RefreshCw size={14} className={loading ? 'animate-spin' : ''} />
          </button>
        </div>
      </div>

      <div role="tablist" className="tabs tabs-boxed w-fit bg-base-200/70">
        {(['activity', 'recovery'] as HistoryTab[]).map((key) => (
          <button
            key={key}
            type="button"
            role="tab"
            className={`tab tab-sm ${tab === key ? 'tab-active' : ''}`}
            onClick={() => setTab(key)}
          >
            {t(`tabs.${key}`)}
          </button>
        ))}
      </div>

      {tab === 'activity' && (
        <ActivityTab
          entries={entries}
          hasMore={hasMore}
          loading={loading}
          loadError={loadError}
          onRetry={() => void loadData(0, false)}
          undoingId={undoingId}
          category={category}
          search={search}
          onlyUndoable={onlyUndoable}
          isSafeModeActive={isSafeModeActive}
          expandedDetailId={expandedDetailId}
          detailSteps={detailSteps}
          detailLoading={detailLoading}
          onCategoryChange={setCategory}
          onSearchChange={setSearch}
          onOnlyUndoableChange={setOnlyUndoable}
          onToggleDetails={(id) => void handleToggleDetails(id)}
          onCloseDetails={() => {
            detailSeqRef.current += 1;
            setExpandedDetailId(null);
            setDetailSteps([]);
          }}
          onRequestUndo={(entry) => void handleRequestUndo(entry)}
          onRequestRedo={(entry) => void handleRequestRedo(entry)}
          onRequestCheckpointRestore={setPreviewCheckpointId}
          onLoadMore={() => void loadData(entries.length, true)}
        />
      )}

      {tab === 'recovery' && (
        <div className="min-h-0 flex-1 space-y-4 overflow-y-auto pb-8">
          {loadError && (
            <div
              role="alert"
              className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-error/35 bg-error/5 px-4 py-3 text-xs text-error"
            >
              <span className="min-w-0 break-words">{loadError}</span>
              <button
                type="button"
                className="btn btn-error btn-outline btn-xs shrink-0 gap-1"
                onClick={() => void loadData(0, false)}
              >
                <RefreshCw size={12} />
                {t('actions.refresh')}
              </button>
            </div>
          )}
          <CheckpointsTab
            checkpoints={checkpoints}
            checkpointLabel={checkpointLabel}
            onLabelChange={setCheckpointLabel}
            onCreate={() => void handleCreateCheckpoint()}
            onRequestRestore={setPreviewCheckpointId}
            onDelete={(id) => void handleDeleteCheckpoint(id)}
            onTogglePin={(id, pinned) => void handleToggleCheckpointPin(id, pinned)}
          />

          <details className="group rounded-xl border border-base-content/10 bg-base-100 p-4">
            <summary className="flex cursor-pointer list-none items-center justify-between gap-2">
              <div>
                <h2 className="flex items-center gap-2 text-sm font-semibold text-base-content">
                  <Layers size={16} className="text-primary" aria-hidden="true" />
                  {t('revisions.title')}
                  {revisions.length > 0 && (
                    <span className="badge badge-ghost badge-xs">{revisions.length}</span>
                  )}
                </h2>
                <p className="mt-0.5 text-xs text-base-content/65">{t('revisions.desc')}</p>
              </div>
              <ChevronDown
                size={16}
                className="shrink-0 text-base-content/50 transition-transform group-open:rotate-180"
              />
            </summary>
            <div className="mt-3">
              <RevisionsTab
                revisions={revisions}
                isSafeModeActive={isSafeModeActive}
                onRestore={(rev) => void handleRestoreRevision(rev)}
              />
            </div>
          </details>

          <section className="rounded-xl border border-base-content/10 bg-base-100 p-4">
            <h2 className="flex items-center gap-2 text-sm font-semibold text-base-content">
              <Archive size={16} className="text-primary" aria-hidden="true" />
              {t('backups.quick_title')}
            </h2>
            <p className="mt-0.5 text-xs text-base-content/65">{t('backups.quick_desc')}</p>
            <div className="mt-3 flex flex-wrap gap-2">
              <button
                type="button"
                className="btn btn-outline btn-sm gap-1.5"
                onClick={() => void handleSnapshotNow()}
              >
                <Camera size={14} />
                {t('actions.snapshot_now')}
              </button>
              <button
                type="button"
                className="btn btn-outline btn-sm gap-1.5"
                onClick={() => void handleRestoreKeyviewer()}
              >
                <RotateCcw size={14} />
                {t('actions.restore_keyviewer')}
              </button>
              <button
                type="button"
                data-testid="history-open-backup-settings"
                className="btn btn-ghost btn-sm gap-1.5 text-primary"
                onClick={() => {
                  setSettingsTab('maintenance');
                  setWorkspaceView('settings');
                }}
              >
                <span>{t('backups.open_settings')}</span>
                <ArrowRight size={14} />
              </button>
            </div>
          </section>
        </div>
      )}

      <UndoPreviewModal
        historyId={previewUndoId}
        onClose={() => setPreviewUndoId(null)}
        onConfirm={handleConfirmUndo}
      />
      <CheckpointPreviewModal
        checkpointId={previewCheckpointId}
        onClose={() => setPreviewCheckpointId(null)}
        onConfirm={handleConfirmCheckpointRestore}
      />
    </div>
  );
}
