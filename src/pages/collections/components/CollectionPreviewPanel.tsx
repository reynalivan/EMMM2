/**
 * CollectionPreviewPanel — Right sidebar showing collection members.
 *
 * Extracted from CollectionsPage. Uses useCollectionPreview hook directly.
 * Replaces CollectionWorkspace for the preview use case.
 */

import {
  ChevronDown,
  GitCompareArrows,
  Layers,
  Lock,
  Package,
  PackageCheck,
  RefreshCw,
  Save,
  Sliders,
  Unlock,
} from 'lucide-react';
import { ExportPackModal } from '@/features/modpack-export';
import { SaveActiveLooksDialog, SwapLockDialog } from '@/features/conflict-report';
import { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useCollectionPreview } from '../hooks/useCollections';
import { CompareCollectionsPanel } from './CompareCollectionsPanel';
import { CollectionTreeView } from './CollectionTreeView';
import { getCollectionDisplayName, useRuntimeLabels } from '../../../shared/lib/runtimeLabels';
import type { CollectionRuntimeSnapshot, CollectionSummary } from '@/entities/collection';
import type { CollectionSwapLockMode } from '@/shared/api/tauri/bindings';
import type { CollectionWorkspaceSource } from '../types';
import WorkspacePanelSkeleton from '@/shared/ui/components/ui/WorkspacePanelSkeleton';
import { formatAppError } from '../../../shared/lib/appError';

interface CollectionPreviewPanelProps {
  source: CollectionWorkspaceSource | null;
  gameId: string | null;
  allCollections?: CollectionSummary[];
  runtimeSnapshot: CollectionRuntimeSnapshot | undefined;
  onToggleSyncIniPreferences?: (collectionId: string, next: boolean) => void;
  onChangeSwapLockMode?: (collectionId: string, next: CollectionSwapLockMode) => void;
  onToggleLock?: (collectionId: string, nextLocked: boolean) => void;
  onSaveActiveChanges?: (collectionId: string) => void;
  isSavingChanges?: boolean;
  isActiveCollectionLocked?: boolean;
  onRequestReplaceMissing?: (
    collectionId: string,
    missingPath: string,
    displayName: string,
    existingMemberPaths: string[],
  ) => void;
  isUpdatingCollection?: boolean;
}

export function CollectionPreviewPanel({
  source,
  gameId,
  allCollections = [],
  runtimeSnapshot,
  onToggleSyncIniPreferences,
  onChangeSwapLockMode,
  onToggleLock,
  onSaveActiveChanges,
  isSavingChanges = false,
  isActiveCollectionLocked = false,
  onRequestReplaceMissing,
  isUpdatingCollection = false,
}: CollectionPreviewPanelProps) {
  const { t } = useTranslation(['collections', 'common', 'layout']);
  const previewQuery = useCollectionPreview(
    source?.kind === 'stored_collection' ? source.collectionId : null,
    gameId,
  );
  const runtimeLabels = useRuntimeLabels();
  const [treeScrollElement, setTreeScrollElement] = useState<HTMLDivElement | null>(null);
  const [exportOpen, setExportOpen] = useState(false);
  const [compareOpen, setCompareOpen] = useState(false);
  const [iniMenuOpen, setIniMenuOpen] = useState(false);
  const [saveLooksOpen, setSaveLooksOpen] = useState(false);
  const [swapLockOpen, setSwapLockOpen] = useState(false);
  const iniMenuRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!iniMenuOpen) return;
    const handleOutside = (event: MouseEvent) => {
      if (iniMenuRef.current && !iniMenuRef.current.contains(event.target as Node)) {
        setIniMenuOpen(false);
      }
    };
    document.addEventListener('mousedown', handleOutside);
    return () => document.removeEventListener('mousedown', handleOutside);
  }, [iniMenuOpen]);

  // No collection selected
  if (!source) {
    return (
      <div className="flex flex-col items-center justify-center p-8 text-center h-full">
        <div className="w-20 h-20 rounded-full bg-base-300 flex items-center justify-center mb-6 text-base-content/20 shadow-inner">
          <Layers size={40} className="opacity-50" />
        </div>
        <h3 className="text-xl font-bold opacity-80 mb-2">{t('collections:preview.title')}</h3>
        <p className="text-base-content/50 max-w-sm leading-relaxed">
          {t('collections:preview.no_selection')}
        </p>
      </div>
    );
  }

  // Loading
  if (source.kind === 'stored_collection' && previewQuery.isLoading) {
    return (
      <div className="flex h-full min-h-125 flex-col" aria-busy="true" role="status">
        <WorkspacePanelSkeleton variant="collection-preview" />
        <span className="sr-only">{t('common:status.loading')}</span>
      </div>
    );
  }

  if (source.kind === 'current_runtime') {
    if (!runtimeSnapshot) {
      return (
        <div className="flex flex-col items-center justify-center p-8 text-center h-full text-base-content/40">
          <Package size={48} className="mb-4 opacity-20" />
          <p>{t('common:status.not_found')}</p>
        </div>
      );
    }

    const displayName = getCollectionDisplayName({
      name: runtimeSnapshot.is_dirty ? null : runtimeSnapshot.active_collection_name,
      isUnsaved: runtimeSnapshot.is_dirty,
      labels: runtimeLabels,
    });

    return (
      <div className="relative flex h-full min-h-0 w-full flex-col">
        <div className="z-10 flex min-h-14 shrink-0 flex-wrap items-center justify-between gap-2 border-b border-base-content/5 bg-base-300 px-4 py-2">
          <div className="flex items-center gap-3 min-w-0 flex-1">
            <div className="flex flex-col min-w-0">
              <h2 className="font-bold text-sm leading-tight flex items-center gap-1.5 min-w-0">
                <span className="truncate">{displayName}</span>
                <span className="badge badge-sm badge-success opacity-90 text-[10px] py-0 h-4 font-medium shrink-0">
                  {t('collections:list.item.active')}
                </span>
              </h2>
              <div className="flex flex-wrap items-center gap-1.5 text-xs text-base-content/55">
                <span className="truncate">
                  {t('collections:preview.stats.mods', {
                    count: runtimeSnapshot.projected_state.summary.active_root_count,
                  })}
                </span>
                {runtimeSnapshot.is_dirty &&
                  runtimeSnapshot.active_collection_id &&
                  runtimeSnapshot.active_collection_name && (
                    <span className="badge badge-xs badge-warning font-medium shrink-0">
                      {t('collections:list.item.modified_from', {
                        name: runtimeSnapshot.active_collection_name,
                      })}
                    </span>
                  )}
              </div>
            </div>
          </div>
          <div className="flex flex-wrap items-center gap-2 shrink-0">
            {runtimeSnapshot.is_dirty &&
              runtimeSnapshot.active_collection_id &&
              onSaveActiveChanges && (
                <button
                  type="button"
                  className="btn btn-primary btn-xs shrink-0 gap-1"
                  disabled={isSavingChanges || isActiveCollectionLocked}
                  title={
                    isActiveCollectionLocked
                      ? t('collections:preview.locked_update_hint')
                      : t('collections:list.item.save_changes')
                  }
                  onClick={() => onSaveActiveChanges(runtimeSnapshot.active_collection_id!)}
                >
                  {isSavingChanges ? (
                    <RefreshCw size={12} className="animate-spin" aria-hidden="true" />
                  ) : isActiveCollectionLocked ? (
                    <Lock size={12} aria-hidden="true" />
                  ) : (
                    <Save size={12} aria-hidden="true" />
                  )}
                  <span>{t('collections:list.item.save_changes')}</span>
                </button>
              )}
            {gameId && runtimeSnapshot.projected_state.active_roots.length > 0 && (
              <button
                type="button"
                className="btn btn-xs btn-ghost gap-1 shrink-0"
                onClick={() => setExportOpen(true)}
                title={t('collections:preview.export_modpack', 'Export Modpack')}
              >
                <PackageCheck size={12} aria-hidden="true" />
                <span>{t('collections:preview.export_short', 'Export')}</span>
              </button>
            )}
          </div>
        </div>
        {gameId && (
          <ExportPackModal
            open={exportOpen}
            gameId={gameId}
            modPaths={runtimeSnapshot.projected_state.active_roots
              .filter((root) => !root.is_missing)
              .map((root) => root.source_path)}
            defaultPackName={displayName}
            onClose={() => setExportOpen(false)}
          />
        )}

        <div
          ref={setTreeScrollElement}
          className="flex-1 overflow-y-auto custom-scrollbar p-4 bg-base-100/50"
        >
          <div className="max-w-3xl mx-auto">
            <CollectionTreeView
              nodes={runtimeSnapshot.current_tree_nodes}
              gameId={gameId}
              colorClass="text-primary"
              emptyMessage={t('collections:preview.empty')}
              scrollElement={treeScrollElement}
              treeIdentity={`runtime:${gameId ?? ''}`}
            />
          </div>
        </div>
      </div>
    );
  }

  if (previewQuery.isError) {
    return (
      <div
        role="alert"
        className="flex h-full flex-col items-center justify-center gap-3 p-8 text-center"
      >
        <p className="text-sm text-error">{formatAppError(previewQuery.error)}</p>
        <button className="btn btn-sm btn-neutral" onClick={() => void previewQuery.refetch()}>
          {t('common:actions.retry')}
        </button>
      </div>
    );
  }

  const preview = previewQuery.data;
  if (!preview) {
    return (
      <div className="flex flex-col items-center justify-center p-8 text-center h-full text-base-content/40">
        <Package size={48} className="mb-4 opacity-20" />
        <p>{t('common:status.not_found')}</p>
      </div>
    );
  }

  const isRunningCollection =
    runtimeSnapshot?.runtime_status === 'clean' &&
    runtimeSnapshot.active_collection_id === preview.collection.id;

  return (
    <div className="relative flex h-full min-h-0 w-full flex-col">
      {/* Header */}
      <div className="z-10 flex min-h-14 shrink-0 flex-wrap items-center justify-between gap-2 border-b border-base-content/5 bg-base-300 px-4 py-2">
        <div className="flex items-center gap-3 min-w-0 flex-1">
          <div className="flex flex-col min-w-0">
            <h2 className="font-bold text-sm leading-tight flex items-center gap-2 truncate">
              <span className="truncate">{preview.collection.name}</span>
              {isRunningCollection && (
                <span className="badge badge-sm badge-success opacity-90 text-[10px] py-0 h-4 font-medium shrink-0">
                  {t('collections:list.item.active')}
                </span>
              )}
              {(preview.collection.swaplock_mode ?? 'inherit') !== 'inherit' && (
                <span
                  className={`badge badge-xs font-medium shrink-0 ${
                    preview.collection.swaplock_mode === 'unlocked'
                      ? 'badge-info badge-outline'
                      : 'badge-warning badge-outline'
                  }`}
                >
                  {t(`collections:preview.swaplock_modes.${preview.collection.swaplock_mode}`)}
                </span>
              )}
            </h2>
            <span className="truncate text-xs text-base-content/55">
              {t('collections:preview.stats.mods', {
                count: preview.projected_state.summary.active_root_count,
              })}
            </span>
          </div>
        </div>
        <div className="flex flex-wrap items-center gap-2 shrink-0">
          {gameId && (
            <div ref={iniMenuRef} className="relative shrink-0">
              <button
                type="button"
                className="btn btn-xs btn-ghost gap-1"
                aria-haspopup="menu"
                aria-expanded={iniMenuOpen}
                onClick={() => setIniMenuOpen((prev) => !prev)}
              >
                <Sliders size={12} aria-hidden="true" />
                <span>{t('collections:preview.ini_keys_menu', 'Variants & Keys')}</span>
                <ChevronDown size={11} aria-hidden="true" />
              </button>
              {iniMenuOpen && (
                <div
                  role="menu"
                  className="absolute right-0 top-full z-30 mt-1 w-64 rounded-xl border border-base-content/15 bg-base-100 p-2 shadow-xl space-y-2"
                >
                  {onToggleSyncIniPreferences && (
                    <label
                      className="flex cursor-pointer items-center justify-between gap-2 border-b border-base-content/10 pb-2 text-xs"
                      title={t(
                        'collections:preview.sync_ini_preferences_hint',
                        'Capture and restore per-mod d3dx_user.ini variant selections with this Collection',
                      )}
                    >
                      <span className="text-base-content/80">
                        {t('collections:preview.sync_ini_preferences', 'INI prefs')}
                      </span>
                      <input
                        type="checkbox"
                        className="toggle toggle-primary toggle-xs"
                        checked={preview.collection.sync_ini_preferences ?? true}
                        disabled={isUpdatingCollection || preview.collection.is_locked}
                        onChange={(event) =>
                          onToggleSyncIniPreferences(preview.collection.id, event.target.checked)
                        }
                      />
                    </label>
                  )}
                  {onChangeSwapLockMode && (
                    <div className="space-y-1 border-b border-base-content/10 pb-2">
                      <label
                        htmlFor="collection-swaplock-policy"
                        className="block text-[11px] font-medium text-base-content/75"
                      >
                        {t('collections:preview.swaplock_policy_label', 'Auto-SwapLock on Apply')}
                      </label>
                      <select
                        id="collection-swaplock-policy"
                        className="select select-bordered select-xs w-full"
                        value={preview.collection.swaplock_mode ?? 'inherit'}
                        disabled={isUpdatingCollection || preview.collection.is_locked}
                        onChange={(event) => {
                          onChangeSwapLockMode(
                            preview.collection.id,
                            event.target.value as CollectionSwapLockMode,
                          );
                        }}
                      >
                        <option value="inherit">
                          {t('collections:preview.swaplock_modes.inherit', 'Keep current state')}
                        </option>
                        <option value="lock_gameplay">
                          {t(
                            'collections:preview.swaplock_modes.lock_gameplay',
                            'Lock gameplay keys',
                          )}
                        </option>
                        <option value="lock_all">
                          {t('collections:preview.swaplock_modes.lock_all', 'Lock all mod keys')}
                        </option>
                        <option value="unlocked">
                          {t(
                            'collections:preview.swaplock_modes.unlocked',
                            'Unlock collection keys',
                          )}
                        </option>
                      </select>
                    </div>
                  )}
                  <button
                    type="button"
                    role="menuitem"
                    className="flex w-full items-center gap-2 rounded-lg px-2 py-1.5 text-left text-xs hover:bg-base-content/8"
                    onClick={() => {
                      setIniMenuOpen(false);
                      setSaveLooksOpen(true);
                    }}
                  >
                    <Save size={12} />
                    <span>
                      {t('collections:preview.save_active_looks', 'Save active looks (Collection)')}
                    </span>
                  </button>
                  <button
                    type="button"
                    role="menuitem"
                    className="flex w-full items-center gap-2 rounded-lg px-2 py-1.5 text-left text-xs hover:bg-base-content/8"
                    onClick={() => {
                      setIniMenuOpen(false);
                      setSwapLockOpen(true);
                    }}
                  >
                    <Lock size={12} />
                    <span>
                      {t('collections:preview.swaplock_guard', 'SwapLock guard (Collection)')}
                    </span>
                  </button>
                  {(onToggleLock || allCollections.length > 1) && (
                    <div className="border-t border-base-content/10 pt-1.5 space-y-1">
                      {onToggleLock && (
                        <button
                          type="button"
                          role="menuitem"
                          className={`flex w-full items-center gap-2 rounded-lg px-2 py-1.5 text-left text-xs hover:bg-base-content/8 ${
                            preview.collection.is_locked ? 'text-warning' : ''
                          }`}
                          disabled={isUpdatingCollection}
                          onClick={() => {
                            onToggleLock(preview.collection.id, !preview.collection.is_locked);
                            setIniMenuOpen(false);
                          }}
                        >
                          {preview.collection.is_locked ? <Lock size={12} /> : <Unlock size={12} />}
                          <span>
                            {preview.collection.is_locked
                              ? t('collections:preview.unlock_collection', 'Unlock')
                              : t('collections:preview.lock_collection', 'Lock')}
                          </span>
                        </button>
                      )}
                      {allCollections.length > 1 && (
                        <button
                          type="button"
                          role="menuitem"
                          className={`flex w-full items-center gap-2 rounded-lg px-2 py-1.5 text-left text-xs hover:bg-base-content/8 ${
                            compareOpen ? 'text-primary font-medium' : ''
                          }`}
                          onClick={() => {
                            setCompareOpen((prev) => !prev);
                            setIniMenuOpen(false);
                          }}
                        >
                          <GitCompareArrows size={12} aria-hidden="true" />
                          <span>{t('collections:compare.title', 'Compare with Collection')}</span>
                        </button>
                      )}
                    </div>
                  )}
                </div>
              )}
            </div>
          )}
          {preview.collection.is_locked && (
            <span className="badge badge-xs badge-warning badge-outline gap-1 shrink-0">
              <Lock size={10} aria-hidden="true" />
              {t('collections:preview.locked_badge', 'Locked')}
            </span>
          )}
          {gameId && preview.projected_state.active_roots.length > 0 && (
            <button
              type="button"
              className="btn btn-xs btn-ghost gap-1 shrink-0"
              onClick={() => setExportOpen(true)}
              title={t('collections:preview.export_modpack', 'Export Modpack')}
            >
              <PackageCheck size={12} aria-hidden="true" />
              <span>{t('collections:preview.export_short', 'Export')}</span>
            </button>
          )}
        </div>
      </div>
      {compareOpen && (
        <CompareCollectionsPanel
          currentCollectionId={preview.collection.id}
          collections={allCollections}
          onClose={() => setCompareOpen(false)}
        />
      )}
      {gameId && (
        <ExportPackModal
          open={exportOpen}
          gameId={gameId}
          modPaths={preview.projected_state.active_roots
            .filter((root) => !root.is_missing)
            .map((root) => root.source_path)}
          defaultPackName={preview.collection.name}
          onClose={() => setExportOpen(false)}
        />
      )}
      {gameId && (
        <>
          <SaveActiveLooksDialog
            open={saveLooksOpen}
            gameId={gameId}
            collectionId={preview.collection.id}
            collectionName={preview.collection.name}
            onClose={() => setSaveLooksOpen(false)}
          />
          <SwapLockDialog
            open={swapLockOpen}
            gameId={gameId}
            collectionId={preview.collection.id}
            collectionName={preview.collection.name}
            onClose={() => setSwapLockOpen(false)}
          />
        </>
      )}

      {preview.projected_state.active_roots.some((root) => root.is_missing) &&
        onRequestReplaceMissing && (
          <div className="border-b border-warning/20 bg-warning/10 px-4 py-2 text-xs space-y-1.5">
            {preview.projected_state.active_roots
              .filter((root) => root.is_missing)
              .map((root) => (
                <div key={root.source_path} className="flex items-center justify-between gap-2">
                  <span className="truncate font-medium text-warning">
                    {root.display_name || root.source_path}
                  </span>
                  <button
                    type="button"
                    className="btn btn-xs btn-warning btn-outline gap-1 shrink-0"
                    disabled={preview.collection.is_locked || isUpdatingCollection}
                    onClick={() =>
                      onRequestReplaceMissing(
                        preview.collection.id,
                        root.source_path,
                        root.display_name || root.source_path,
                        preview.projected_state.active_roots.map((r) => r.source_path),
                      )
                    }
                  >
                    <RefreshCw size={11} />
                    {t('collections:preview.replace_missing', 'Replace')}
                  </button>
                </div>
              ))}
          </div>
        )}

      {/* Tree view */}
      <div
        ref={setTreeScrollElement}
        className="flex-1 overflow-y-auto custom-scrollbar p-4 bg-base-100/50"
      >
        <div className="max-w-3xl mx-auto">
          <CollectionTreeView
            nodes={preview.tree_nodes}
            gameId={gameId}
            colorClass="text-primary"
            emptyMessage={t('collections:preview.empty')}
            scrollElement={treeScrollElement}
            treeIdentity={`collection:${source.collectionId}`}
          />
        </div>
      </div>
    </div>
  );
}
