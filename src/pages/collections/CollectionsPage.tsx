/**
 * CollectionsPage — Thin layout component for the collections feature.
 *
 * **658 → ~120 lines** — All state derivation removed.
 * Backend computes: active collection, undo target, dirty state, signatures.
 * Frontend renders the runtime status, collection list, and preview.
 *
 * Replaces: 6 useMemo chains, 3 useEffect syncs, resolveActiveCollection,
 *           findWorkspaceRowByCollectionId.
 */

import { useState, useCallback, useEffect, useMemo } from 'react';
import { History, Keyboard, PackagePlus, RotateCcw, Save, Trash2, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useActiveGame } from '@/entities/game';
import { useSafeModeActive, useSettings } from '@/entities/settings';
import { formatOsShortcutFromKeyEvent } from '@/shared/lib/keybindLabels';
import { formatAppError, extractMissingModsPayload } from '../../shared/lib/appError';
import { toast } from '@/shared/ui/toast';

import { useCollectionRuntime } from './hooks/useCollectionRuntime';
import {
  useClearLastChanges,
  useCollections,
  useDeleteCollection,
  useReplaceCollectionModMember,
  useRestoreLastChanges,
  useSaveCollectionChanges,
  useSetCollectionLocked,
  useUpdateCollection,
} from './hooks/useCollections';
import { ReplaceMissingModModal } from './components/ReplaceMissingModModal';
import { CollectionList } from './components/CollectionList';
import { CollectionPreviewPanel } from './components/CollectionPreviewPanel';
import { SaveCollectionModal } from './components/SaveCollectionModal';
import { ApplyCollectionModal } from './components/ApplyCollectionModal';
import {
  buildCollectionWorkspaceRows,
  CURRENT_RUNTIME_ROW_ID,
  filterCollectionRowsBySafety,
  isCollectionWorkspaceSourceEqual,
  type CollectionListRow,
  type CollectionSaveRequest,
  type CollectionWorkspaceSource,
} from './types';
import { useAppStore } from '@/app/store';
import { SafetyFilterControl } from '../../shared/ui/components/ui/SafetyFilterControl';
import ConfirmDialog from '@/shared/ui/components/ui/ConfirmDialog';
import {
  WorkspaceContextBar,
  WorkspacePageContent,
  WorkspacePageFrame,
} from '@/shared/ui/components/layout/WorkspacePageFrame';
import { ImportShareCodeModal } from '@/features/modpack-export';

export default function CollectionsPage() {
  const { t } = useTranslation(['collections', 'common']);
  const { activeGame } = useActiveGame();
  const { settings, saveHotkeyConfiguration } = useSettings();

  const gameId = activeGame?.id ?? null;
  const presetShortcuts = (settings?.hotkeys?.preset_shortcuts ?? []).filter(
    (entry) => entry.game_id === gameId,
  );
  const safetyFilter = useAppStore((state) => state.safetyFilter);
  const setSafetyFilter = useAppStore((state) => state.setSafetyFilter);

  // ── v2 Queries ──
  const runtime = useCollectionRuntime(gameId);
  const collections = useCollections(gameId);

  // ── v2 Mutations ──
  const deleteMutation = useDeleteCollection();
  const updateMutation = useUpdateCollection();
  const setLockedMutation = useSetCollectionLocked();
  const replaceMemberMutation = useReplaceCollectionModMember();
  const saveChangesMutation = useSaveCollectionChanges();
  const restoreLastChangesMutation = useRestoreLastChanges();
  const clearLastChangesMutation = useClearLastChanges();

  // ── Local UI State ──
  const [selectedSource, setSelectedSource] = useState<CollectionWorkspaceSource | null>(null);
  const [saveModalOpen, setSaveModalOpen] = useState(false);
  const [shareImportOpen, setShareImportOpen] = useState(false);
  const [shortcutTarget, setShortcutTarget] = useState<{ id: string; name: string } | null>(null);
  const [draftShortcut, setDraftShortcut] = useState('');
  const [savingShortcut, setSavingShortcut] = useState(false);
  const [saveRequest, setSaveRequest] = useState<CollectionSaveRequest | null>(null);
  const [applyTargetId, setApplyTargetId] = useState<string | null>(null);
  const [pendingMissingMods, setPendingMissingMods] = useState<{
    collectionId: string;
    count: number;
  } | null>(null);
  const [replaceTarget, setReplaceTarget] = useState<{
    collectionId: string;
    missingPath: string;
    displayName: string;
    existingMemberPaths: string[];
  } | null>(null);

  // Reset selection when game changes so stale cross-game IDs don't cause failed preview queries.
  useEffect(() => {
    setSelectedSource(null);
    setApplyTargetId(null);
    setSaveRequest(null);
    setPendingMissingMods(null);
    setReplaceTarget(null);
    setShortcutTarget(null);
    setDraftShortcut('');
    setSaveModalOpen(false);
    setShareImportOpen(false);
  }, [gameId]);

  const allRows = useMemo<CollectionListRow[]>(() => {
    return buildCollectionWorkspaceRows(
      collections.data ?? [],
      runtime.data,
      t('list.item.current_runtime', 'Current changes'),
    );
  }, [collections.data, runtime.data, t]);

  const safeModeActive = useSafeModeActive(gameId);
  const rows = useMemo<CollectionListRow[]>(() => {
    return filterCollectionRowsBySafety(allRows, safetyFilter, safeModeActive);
  }, [allRows, safeModeActive, safetyFilter]);

  const activeRowId = useMemo(() => {
    const hasCurrentRuntime = allRows.some((row) => row.kind === 'current_runtime');
    if (runtime.data?.is_dirty && hasCurrentRuntime) {
      return CURRENT_RUNTIME_ROW_ID;
    }

    return runtime.data?.active_collection_id ?? null;
  }, [allRows, runtime.data]);

  const isActiveRowFilteredOut =
    activeRowId !== null && !rows.some((row) => row.rowId === activeRowId);

  const effectiveSource = useMemo<CollectionWorkspaceSource | null>(() => {
    const hasCurrentRuntime = rows.some((row) => row.kind === 'current_runtime');
    const hasStoredCollection = (collectionId: string) =>
      rows.some((row) => row.kind === 'stored_collection' && row.collection.id === collectionId);

    if (selectedSource) {
      if (selectedSource.kind === 'current_runtime' && hasCurrentRuntime) {
        return selectedSource;
      }
      if (
        selectedSource.kind === 'stored_collection' &&
        hasStoredCollection(selectedSource.collectionId)
      ) {
        return selectedSource;
      }
    }

    if (runtime.data?.is_dirty && hasCurrentRuntime) {
      return { kind: 'current_runtime' };
    }

    const activeCollectionId = runtime.data?.active_collection_id;
    if (activeCollectionId && hasStoredCollection(activeCollectionId)) {
      return { kind: 'stored_collection', collectionId: activeCollectionId };
    }

    const firstStored = rows.find((row) => row.kind === 'stored_collection');
    if (firstStored && firstStored.kind === 'stored_collection') {
      return { kind: 'stored_collection', collectionId: firstStored.collection.id };
    }

    if (hasCurrentRuntime) {
      return { kind: 'current_runtime' };
    }

    return null;
  }, [runtime.data, rows, selectedSource]);

  useEffect(() => {
    if (isCollectionWorkspaceSourceEqual(selectedSource, effectiveSource)) {
      return;
    }
    setSelectedSource(effectiveSource);
  }, [effectiveSource, selectedSource]);

  const effectiveSelectedId = effectiveSource
    ? effectiveSource.kind === 'current_runtime'
      ? CURRENT_RUNTIME_ROW_ID
      : effectiveSource.collectionId
    : null;

  // ── Handlers ──
  const handleSelect = useCallback((rowId: string) => {
    if (rowId === CURRENT_RUNTIME_ROW_ID) {
      setSelectedSource({ kind: 'current_runtime' });
      return;
    }

    setSelectedSource({ kind: 'stored_collection', collectionId: rowId });
  }, []);

  const handleApply = useCallback(
    (collectionId: string, _name: string) => {
      if (!gameId) return;
      setSelectedSource({ kind: 'stored_collection', collectionId });
      setApplyTargetId(collectionId);
    },
    [gameId],
  );

  const handleDelete = useCallback(
    (collectionId: string) => {
      if (!gameId) return;
      deleteMutation.mutate(
        { gameId, id: collectionId },
        {
          onSuccess: () => {
            setSelectedSource((current) => {
              if (current?.kind !== 'stored_collection' || current.collectionId !== collectionId) {
                return current;
              }

              return null;
            });
          },
        },
      );
    },
    [gameId, deleteMutation],
  );

  const handleRename = useCallback(
    (collectionId: string, newName: string) => {
      if (!gameId) return;
      updateMutation.mutate({ gameId, id: collectionId, name: newName });
    },
    [gameId, updateMutation],
  );

  const handleSave = useCallback((request: CollectionSaveRequest) => {
    setSaveRequest(request);
    setSaveModalOpen(true);
  }, []);

  const handleSaveChanges = useCallback(
    async (collectionId: string) => {
      if (!gameId) return;
      try {
        await saveChangesMutation.mutateAsync({
          gameId,
          collectionId,
          confirmRemoveMissing: false,
        });
      } catch (error) {
        const missing = extractMissingModsPayload(error);
        if (!missing) return;
        setPendingMissingMods({ collectionId, count: missing.paths.length });
      }
    },
    [gameId, saveChangesMutation],
  );

  const confirmRemoveMissing = useCallback(async () => {
    if (!gameId || !pendingMissingMods) return;
    try {
      await saveChangesMutation.mutateAsync({
        gameId,
        collectionId: pendingMissingMods.collectionId,
        confirmRemoveMissing: true,
      });
      setPendingMissingMods(null);
    } catch {
      /* Error toast handled by useSaveCollectionChanges.onError */
    }
  }, [gameId, pendingMissingMods, saveChangesMutation]);

  const openShortcutEditor = useCallback(
    (collectionId: string, collectionName: string) => {
      const existing = (settings?.hotkeys?.preset_shortcuts ?? []).find(
        (entry) => entry.game_id === gameId && entry.collection_id === collectionId,
      );
      setShortcutTarget({ id: collectionId, name: collectionName });
      setDraftShortcut(existing?.shortcut ?? '');
    },
    [gameId, settings?.hotkeys?.preset_shortcuts],
  );

  const saveCollectionShortcut = useCallback(
    async (shortcutValue: string) => {
      if (!gameId || !shortcutTarget) return;
      if (!settings?.hotkeys || !settings.keyviewer) {
        toast.warning(
          t(
            'collections:shortcut.settings_unavailable',
            'Hotkey settings are still loading. Please try again.',
          ),
        );
        return;
      }
      setSavingShortcut(true);
      try {
        const trimmed = shortcutValue.trim();
        const current = settings.hotkeys.preset_shortcuts ?? [];
        const rest = current.filter(
          (entry) => !(entry.game_id === gameId && entry.collection_id === shortcutTarget.id),
        );
        const nextShortcuts = trimmed
          ? [
              ...rest,
              {
                id:
                  current.find(
                    (entry) =>
                      entry.game_id === gameId && entry.collection_id === shortcutTarget.id,
                  )?.id ?? `preset-hk-${Date.now()}`,
                game_id: gameId,
                collection_id: shortcutTarget.id,
                shortcut: trimmed,
                enabled: true,
              },
            ]
          : rest;
        await saveHotkeyConfiguration(
          settings.revision ?? 0,
          { ...settings.hotkeys, preset_shortcuts: nextShortcuts },
          settings.keyviewer,
        );
        toast.success(
          trimmed
            ? `Shortcut ${trimmed} saved for "${shortcutTarget.name}"`
            : `Shortcut removed for "${shortcutTarget.name}"`,
        );
        setShortcutTarget(null);
      } catch (err) {
        toast.error(formatAppError(err));
      } finally {
        setSavingShortcut(false);
      }
    },
    [gameId, saveHotkeyConfiguration, settings, shortcutTarget, t],
  );

  // ── No active game guard ──
  if (!activeGame) {
    return (
      <WorkspacePageFrame>
        <div className="grid flex-1 place-items-center p-6">
          <div className="workspace-surface max-w-md p-6 text-center">
            <h2 className="text-lg font-semibold">{t('collections:page.no_active_game.title')}</h2>
            <p className="text-sm text-base-content/70 mt-2">
              {t('collections:page.no_active_game.desc')}
            </p>
          </div>
        </div>
      </WorkspacePageFrame>
    );
  }

  return (
    <WorkspacePageFrame
      context={
        <WorkspaceContextBar
          description={t('collections:page.desc')}
          tools={
            <div className="flex flex-wrap items-center gap-2">
              <SafetyFilterControl value={safetyFilter} onChange={setSafetyFilter} />
              <button
                type="button"
                className="btn btn-ghost btn-sm gap-1.5 whitespace-nowrap border border-base-content/10"
                onClick={() => setShareImportOpen(true)}
              >
                <PackagePlus size={14} aria-hidden="true" />
                {t('collections:share_import.import_btn', 'Import Code')}
              </button>
              <button
                type="button"
                className="btn btn-primary btn-sm gap-2 whitespace-nowrap"
                onClick={() => setSaveModalOpen(true)}
              >
                <Save size={14} />
                {t('collections:page.actions.save_current')}
              </button>
            </div>
          }
        />
      }
    >
      <WorkspacePageContent className="flex min-h-0 flex-col gap-4 lg:h-full">
        {runtime.data?.last_changes?.source === 'draft' && (
          <div className="mb-4 flex flex-col gap-3 rounded-xl border border-warning/25 bg-warning/8 p-3 sm:flex-row sm:items-center sm:justify-between">
            <div className="flex min-w-0 items-center gap-3">
              <History className="shrink-0 text-warning" size={20} />
              <div>
                <div className="font-semibold">{t('last_changes.title', 'Last changes')}</div>
                <div className="text-xs text-base-content/60">
                  {t(
                    'last_changes.description',
                    'A modified or unsaved runtime was preserved before switching collections.',
                  )}
                </div>
              </div>
            </div>
            <div className="flex flex-wrap gap-2">
              {runtime.data.last_changes.collection_id && (
                <button
                  className="btn btn-xs btn-ghost"
                  onClick={() => {
                    setSaveRequest({
                      mode: 'clone_snapshot',
                      sourceCollectionId: runtime.data?.last_changes?.collection_id ?? null,
                    });
                    setSaveModalOpen(true);
                  }}
                >
                  <Save size={13} /> {t('last_changes.save_as', 'Save as collection')}
                </button>
              )}
              <button
                className="btn btn-xs btn-primary"
                disabled={restoreLastChangesMutation.isPending}
                onClick={() => gameId && restoreLastChangesMutation.mutate(gameId)}
              >
                <RotateCcw size={13} /> {t('last_changes.restore', 'Restore')}
              </button>
              <button
                className="btn btn-xs btn-ghost text-error"
                disabled={clearLastChangesMutation.isPending}
                onClick={() => gameId && clearLastChangesMutation.mutate(gameId)}
              >
                <Trash2 size={13} /> {t('last_changes.clear', 'Clear')}
              </button>
            </div>
          </div>
        )}

        {/* Main Grid */}
        <div className="grid min-h-0 flex-1 grid-cols-1 gap-4 lg:grid-cols-12 lg:overflow-hidden">
          {/* LEFT: Collection List */}
          <div className="flex min-h-0 flex-col lg:col-span-8">
            <div className="workspace-surface flex flex-1 flex-col overflow-hidden">
              {isActiveRowFilteredOut && (
                <div className="flex items-center justify-between gap-3 border-b border-warning/15 bg-warning/[0.06] px-4 py-2 text-xs text-base-content/70">
                  <span>{t('list.active_filtered')}</span>
                  <button
                    type="button"
                    className="btn btn-ghost btn-xs text-warning"
                    onClick={() => setSafetyFilter('all')}
                  >
                    {t('list.show_active')}
                  </button>
                </div>
              )}
              <div className="card-body relative min-h-75 flex-1 overflow-auto p-0 custom-scrollbar lg:min-h-0">
                <CollectionList
                  rows={rows}
                  selectedId={effectiveSelectedId}
                  isLoading={collections.isLoading}
                  isError={collections.isError}
                  error={collections.error}
                  onSelect={handleSelect}
                  onApply={handleApply}
                  onDelete={handleDelete}
                  onRename={handleRename}
                  onSave={handleSave}
                  onSaveChanges={handleSaveChanges}
                  onToggleLock={(collectionId, isLocked) => {
                    if (!gameId) return;
                    setLockedMutation.mutate({ gameId, collectionId, isLocked });
                  }}
                  onEditShortcut={openShortcutEditor}
                  activeCollectionId={runtime.data?.active_collection_id}
                  runtimeStatus={runtime.data?.runtime_status}
                  presetShortcuts={presetShortcuts}
                  isApplying={!!applyTargetId}
                  isDeleting={deleteMutation.isPending}
                  isSavingChanges={saveChangesMutation.isPending}
                />
              </div>
            </div>
          </div>

          {/* RIGHT: Preview Panel */}
          <div className="workspace-surface lg:col-span-4 flex min-h-0 flex-col overflow-hidden">
            <CollectionPreviewPanel
              source={effectiveSource}
              gameId={gameId}
              allCollections={collections.data ?? []}
              runtimeSnapshot={runtime.data}
              isUpdatingCollection={
                updateMutation.isPending ||
                setLockedMutation.isPending ||
                replaceMemberMutation.isPending
              }
              onToggleSyncIniPreferences={(collectionId, syncIniPreferences) => {
                if (!gameId) return;
                updateMutation.mutate({ gameId, id: collectionId, syncIniPreferences });
              }}
              onChangeSwapLockMode={(collectionId, swaplockMode) => {
                if (!gameId) return;
                updateMutation.mutate({ gameId, id: collectionId, swaplockMode });
              }}
              onToggleLock={(collectionId, isLocked) => {
                if (!gameId) return;
                setLockedMutation.mutate({ gameId, collectionId, isLocked });
              }}
              onSaveActiveChanges={(collectionId) => void handleSaveChanges(collectionId)}
              isSavingChanges={saveChangesMutation.isPending}
              isActiveCollectionLocked={Boolean(
                runtime.data?.active_collection_id &&
                collections.data?.some(
                  (c) => c.id === runtime.data?.active_collection_id && c.is_locked,
                ),
              )}
              onRequestReplaceMissing={(
                collectionId,
                missingPath,
                displayName,
                existingMemberPaths,
              ) => {
                setReplaceTarget({ collectionId, missingPath, displayName, existingMemberPaths });
              }}
            />
          </div>
        </div>

        {replaceTarget && gameId && (
          <ReplaceMissingModModal
            gameId={gameId}
            missingPath={replaceTarget.missingPath}
            displayName={replaceTarget.displayName}
            existingMemberPaths={replaceTarget.existingMemberPaths}
            isSubmitting={replaceMemberMutation.isPending}
            onClose={() => setReplaceTarget(null)}
            onConfirm={(newModId) => {
              replaceMemberMutation.mutate(
                {
                  gameId,
                  collectionId: replaceTarget.collectionId,
                  oldModPath: replaceTarget.missingPath,
                  newModId,
                },
                { onSuccess: () => setReplaceTarget(null) },
              );
            }}
          />
        )}

        {saveModalOpen && (
          <SaveCollectionModal
            onClose={() => {
              setSaveModalOpen(false);
              setSaveRequest(null);
            }}
            saveMode={saveRequest?.mode}
            sourceCollectionId={saveRequest?.sourceCollectionId ?? null}
            onSaved={(collectionId) => {
              setSelectedSource({ kind: 'stored_collection', collectionId });
            }}
          />
        )}
        {applyTargetId && (
          <ApplyCollectionModal
            collectionId={applyTargetId}
            swaplockMode={
              collections.data?.find((item) => item.id === applyTargetId)?.swaplock_mode ??
              'inherit'
            }
            onClose={() => setApplyTargetId(null)}
          />
        )}
        <ConfirmDialog
          open={pendingMissingMods !== null}
          title={t('last_changes.title')}
          message={t('last_changes.remove_missing_confirm', {
            count: pendingMissingMods?.count ?? 0,
          })}
          danger
          onCancel={() => setPendingMissingMods(null)}
          onConfirm={() => void confirmRemoveMissing()}
        />
        <ImportShareCodeModal
          open={shareImportOpen}
          activeGameId={gameId}
          activeGameType={activeGame?.game_type != null ? String(activeGame.game_type) : null}
          onClose={() => setShareImportOpen(false)}
          onOpenModId={(modId) => {
            useAppStore.getState().openDiscoverModTarget(modId, null, gameId);
          }}
        />
        {shortcutTarget && (
          <dialog open className="modal modal-open modal-bottom sm:modal-middle">
            <div className="modal-box max-w-sm border border-base-content/10 bg-base-100 shadow-none">
              <div className="flex items-center justify-between gap-2">
                <h3 className="flex items-center gap-2 text-base font-semibold">
                  <Keyboard size={16} className="text-primary" aria-hidden="true" />
                  {t('shortcut.title', 'Collection Shortcut')}
                </h3>
                <button
                  type="button"
                  className="btn btn-ghost btn-xs btn-square"
                  aria-label={t('common:actions.close', 'Close')}
                  onClick={() => setShortcutTarget(null)}
                >
                  <X size={15} aria-hidden="true" />
                </button>
              </div>
              <p className="mt-1 text-xs text-base-content/65">
                {t('shortcut.desc_prefix', 'Assign a global hotkey to apply')}{' '}
                <strong>{shortcutTarget.name}</strong> {t('shortcut.desc_suffix', 'while in game.')}
              </p>
              <input
                type="text"
                className="input input-bordered input-sm mt-3 w-full text-center font-mono"
                placeholder="Press keys (e.g. Ctrl+Alt+1)..."
                aria-label="Collection shortcut key"
                value={draftShortcut}
                disabled={savingShortcut}
                onKeyDown={(event) => {
                  const combo = formatOsShortcutFromKeyEvent(event);
                  if (!combo) return;
                  event.preventDefault();
                  setDraftShortcut(combo);
                }}
                onChange={(event) => setDraftShortcut(event.target.value)}
              />
              <div className="modal-action mt-4 justify-between">
                <button
                  type="button"
                  className="btn btn-ghost btn-sm text-error"
                  disabled={savingShortcut}
                  onClick={() => void saveCollectionShortcut('')}
                >
                  {t('last_changes.clear', 'Clear')}
                </button>
                <div className="flex items-center gap-2">
                  <button
                    type="button"
                    className="btn btn-ghost btn-sm"
                    disabled={savingShortcut}
                    onClick={() => setShortcutTarget(null)}
                  >
                    {t('common:actions.cancel', 'Cancel')}
                  </button>
                  <button
                    type="button"
                    className="btn btn-primary btn-sm"
                    disabled={savingShortcut || !draftShortcut.trim()}
                    onClick={() => void saveCollectionShortcut(draftShortcut)}
                  >
                    {t('common:actions.save', 'Save')}
                  </button>
                </div>
              </div>
            </div>
            <form method="dialog" className="modal-backdrop bg-overlay-mask">
              <button type="button" onClick={() => setShortcutTarget(null)}>
                {t('common:actions.close', 'Close')}
              </button>
            </form>
          </dialog>
        )}
      </WorkspacePageContent>
    </WorkspacePageFrame>
  );
}
