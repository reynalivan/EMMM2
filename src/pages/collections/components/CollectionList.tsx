/**
 * CollectionList — Left panel showing all collections for the active game.
 *
 * Extracted from CollectionsPage. Replaces the inline table + workspaceRows chain.
 * Uses v2 types directly — no intermediary transformation.
 */

import ListStateView from '../../../shared/ui/components/ui/ListStateView';
import {
  Layers,
  Trash2,
  Edit2,
  Check,
  X,
  PlayCircle,
  Loader2,
  Save,
  Lock,
  Unlock,
  Keyboard,
  RotateCcw,
  MoreHorizontal,
} from 'lucide-react';
import { useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useAppStore } from '@/app/store';
import type { PresetHotkeyBinding } from '@/shared/api/tauri/bindings';
import type { CollectionListRow, CollectionSaveRequest } from '../types';
import { DeleteCollectionModal } from './DeleteCollectionModal';

interface CollectionListProps {
  rows: CollectionListRow[];
  selectedId: string | null;
  isLoading: boolean;
  isError?: boolean;
  error?: unknown;
  onSelect: (id: string) => void;
  onApply: (id: string, name: string) => void;
  onDelete: (id: string) => void;
  onRename: (id: string, newName: string) => void;
  onSave?: (request: CollectionSaveRequest) => void;
  onSaveChanges?: (collectionId: string) => void;
  onToggleLock?: (collectionId: string, nextLocked: boolean) => void;
  onEditShortcut?: (collectionId: string, collectionName: string) => void;
  activeCollectionId?: string | null;
  runtimeStatus?: 'clean' | 'modified' | 'unsaved';
  presetShortcuts?: PresetHotkeyBinding[];
  isApplying: boolean;
  isDeleting: boolean;
  isSavingChanges?: boolean;
}

export function CollectionList({
  rows,
  selectedId,
  isLoading,
  isError = false,
  error = null,
  onSelect,
  onApply,
  onDelete,
  onRename,
  onSave,
  onSaveChanges,
  onToggleLock,
  onEditShortcut,
  activeCollectionId = null,
  runtimeStatus = 'unsaved',
  presetShortcuts = [],
  isApplying,
  isDeleting,
  isSavingChanges = false,
}: CollectionListProps) {
  const { t } = useTranslation('collections');
  const [editingId, setEditingId] = useState<string | null>(null);
  const [editName, setEditName] = useState('');
  const [openMenuId, setOpenMenuId] = useState<string | null>(null);
  const [collectionToDelete, setCollectionToDelete] = useState<{ id: string; name: string } | null>(
    null,
  );
  useEffect(() => {
    if (!openMenuId) return;
    const handleOutside = () => setOpenMenuId(null);
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') setOpenMenuId(null);
    };
    window.addEventListener('pointerdown', handleOutside);
    window.addEventListener('keydown', handleKeyDown);
    return () => {
      window.removeEventListener('pointerdown', handleOutside);
      window.removeEventListener('keydown', handleKeyDown);
    };
  }, [openMenuId]);
  const presetShortcutsByCollectionId = useMemo(() => {
    const map = new Map<string, PresetHotkeyBinding[]>();
    for (const hk of presetShortcuts) {
      if (!(hk.enabled ?? true)) continue;
      const existing = map.get(hk.collection_id);
      if (existing) {
        existing.push(hk);
      } else {
        map.set(hk.collection_id, [hk]);
      }
    }
    return map;
  }, [presetShortcuts]);

  const startEdit = (collectionId: string, name: string) => {
    setEditingId(collectionId);
    setEditName(name);
  };

  const cancelEdit = () => {
    setEditingId(null);
    setEditName('');
  };

  const saveEdit = (collectionId: string, currentName: string) => {
    if (!editName.trim() || editName.trim() === currentName) {
      cancelEdit();
      return;
    }
    onRename(collectionId, editName.trim());
    setEditingId(null);
  };

  if (isLoading || isError) {
    return (
      <ListStateView
        isLoading={isLoading}
        isError={isError}
        error={error}
        errorFallback={t('collections:list.load_failed')}
      />
    );
  }

  if (rows.length === 0) {
    return (
      <div className="flex flex-col items-center justify-center p-8 text-center h-full absolute inset-0">
        <div className="w-16 h-16 rounded-full bg-base-300 flex items-center justify-center mb-4 text-base-content/30 mt-8">
          <Layers size={32} />
        </div>
        <h3 className="text-lg font-medium opacity-80 mb-2">
          {t('list.empty_all', 'No collections found')}
        </h3>
        <p className="text-sm text-muted max-w-sm">
          {t(
            'list.empty_all_desc',
            'Create your first collection by clicking "Save Current State" at the top right.',
          )}
        </p>
      </div>
    );
  }

  return (
    <>
      <table className="table table-auto min-w-[46rem] w-full">
        <thead className="sticky top-0 z-10 border-b border-base-content/5 bg-base-200 shadow-sm">
          <tr className="border-none text-base-content/50">
            <th className="min-w-[14rem]">{t('list.table.name')}</th>
            <th className="w-24 whitespace-nowrap">{t('list.table.mods')}</th>
            <th className="w-[1%] whitespace-nowrap text-right pr-4">{t('list.table.actions')}</th>
          </tr>
        </thead>
        <tbody>
          {rows.map((row) => {
            const collection = row.kind === 'stored_collection' ? row.collection : null;
            const rowId = row.rowId;
            const isSelected = rowId === selectedId;
            const isEditing = collection ? editingId === collection.id : false;
            const isCurrentRuntime = row.kind === 'current_runtime';
            const isActiveBaseline = collection !== null && collection.id === activeCollectionId;
            const isRunningState =
              isCurrentRuntime || (isActiveBaseline && runtimeStatus === 'clean');
            const label = collection ? collection.name : isCurrentRuntime ? row.label : '';
            const modCount = collection
              ? collection.mod_count
              : isCurrentRuntime
                ? row.modCount
                : 0;

            return (
              <tr
                key={rowId}
                onClick={() => onSelect(rowId)}
                className={`hover border-base-content/5 transition-colors group cursor-pointer ${
                  isSelected ? 'bg-primary/10 border-l-2 border-l-primary' : ''
                }`}
              >
                <td className="pl-4">
                  {isEditing && collection ? (
                    <div className="flex items-center gap-2">
                      <input
                        type="text"
                        className="input input-sm input-bordered w-full min-w-0 max-w-full"
                        value={editName}
                        onChange={(e) => setEditName(e.target.value)}
                        onClick={(e) => e.stopPropagation()}
                        autoFocus
                        onKeyDown={(e) => {
                          if (e.key === 'Enter') saveEdit(collection.id, collection.name);
                          if (e.key === 'Escape') cancelEdit();
                        }}
                      />
                      <button
                        className="btn btn-xs btn-square btn-success text-success-content shrink-0"
                        onClick={(e) => {
                          e.stopPropagation();
                          saveEdit(collection.id, collection.name);
                        }}
                      >
                        <Check size={14} />
                      </button>
                      <button
                        className="btn btn-xs btn-square btn-ghost shrink-0"
                        onClick={(e) => {
                          e.stopPropagation();
                          cancelEdit();
                        }}
                      >
                        <X size={14} />
                      </button>
                    </div>
                  ) : (
                    <div className="font-medium text-[15px] flex items-center gap-2">
                      <span className="truncate min-w-0 max-w-full">{label}</span>
                      {isRunningState && (
                        <span className="badge badge-sm badge-success opacity-90 text-[10px] py-0 h-4 font-medium shrink-0">
                          {t('list.item.active')}
                        </span>
                      )}
                      {isCurrentRuntime && (
                        <span className="badge badge-sm badge-ghost opacity-80 text-[10px] py-0 h-4 font-medium shrink-0">
                          {t('list.item.unsaved')}
                        </span>
                      )}
                      {isActiveBaseline && runtimeStatus === 'modified' && (
                        <span className="badge badge-sm badge-warning badge-outline text-[10px] py-0 h-4 font-medium shrink-0">
                          {t('list.item.modified')}
                        </span>
                      )}
                      {collection && (
                        <span
                          className={`badge badge-sm opacity-85 text-[10px] py-0 h-4 font-medium shrink-0 ${
                            collection.is_safe
                              ? 'badge-success badge-outline'
                              : 'badge-error badge-outline'
                          }`}
                        >
                          {collection.is_safe ? t('tab.safe', 'SAFE') : t('tab.unsafe', 'UNSAFE')}
                        </span>
                      )}
                      {collection &&
                        presetShortcutsByCollectionId.get(collection.id)?.map((hk) => (
                          <button
                            key={hk.id}
                            type="button"
                            className="kbd kbd-xs font-mono text-[10px] text-info shrink-0 cursor-pointer hover:border-info"
                            title={t('list.item.shortcut_hint', {
                              key: hk.shortcut,
                              defaultValue: `Preset shortcut: ${hk.shortcut} (click to edit)`,
                            })}
                            onClick={(event) => {
                              event.stopPropagation();
                              if (onEditShortcut) {
                                onEditShortcut(collection.id, collection.name);
                                return;
                              }
                              const store = useAppStore.getState();
                              store.setSettingsTab('hotkeys');
                              store.setWorkspaceView('settings');
                            }}
                          >
                            {hk.shortcut}
                          </button>
                        ))}
                      {collection && collection.is_locked && (
                        <span
                          className="badge badge-sm badge-warning badge-outline opacity-90 text-[10px] py-0 h-4 gap-1 font-medium shrink-0"
                          title={t(
                            'preview.locked_hint',
                            'Read-only collection: unlock before editing, replacing, or deleting',
                          )}
                        >
                          <Lock size={10} aria-hidden="true" />
                          {t('preview.locked_badge', 'Locked')}
                        </span>
                      )}
                      {collection && (
                        <button
                          className="btn btn-xs btn-square btn-ghost shrink-0 text-base-content/40 opacity-100 transition-opacity hover:text-base-content sm:opacity-0 sm:group-hover:opacity-100"
                          disabled={collection.is_locked}
                          onClick={(e) => {
                            e.stopPropagation();
                            startEdit(collection.id, collection.name);
                          }}
                          title={
                            collection.is_locked
                              ? t(
                                  'preview.locked_hint',
                                  'Read-only collection: unlock before editing, replacing, or deleting',
                                )
                              : t('list.item.rename')
                          }
                        >
                          <Edit2 size={12} />
                        </button>
                      )}
                    </div>
                  )}
                </td>
                <td className="whitespace-nowrap">
                  <span className="text-xs font-medium text-base-content/55 tabular-nums whitespace-nowrap">
                    {t('list.item.mod_count', { count: modCount })}
                  </span>
                </td>
                <td className="whitespace-nowrap text-right pr-4">
                  <div className="inline-flex items-center justify-end gap-1.5 whitespace-nowrap">
                    {isCurrentRuntime ? (
                      onSave ? (
                        <button
                          className="btn btn-sm btn-outline border-base-content/15 bg-transparent hover:bg-base-content/5 hover:border-base-content/25 shrink-0 whitespace-nowrap"
                          onClick={(e) => {
                            e.stopPropagation();
                            onSave({
                              mode: 'save_current_state',
                              sourceCollectionId: null,
                            });
                          }}
                        >
                          <Save size={14} />
                          {t('actions.save_current', 'Save')}
                        </button>
                      ) : null
                    ) : isActiveBaseline ? (
                      runtimeStatus === 'modified' && (onSaveChanges || collection) ? (
                        <div className="inline-flex items-center gap-1.5 shrink-0 whitespace-nowrap">
                          {collection && (
                            <button
                              type="button"
                              className="btn btn-sm btn-ghost text-base-content/65 hover:text-base-content shrink-0 whitespace-nowrap"
                              title={t(
                                'list.item.reset_modified_hint',
                                'Revert active mods back to this saved collection',
                              )}
                              onClick={(e) => {
                                e.stopPropagation();
                                onApply(collection.id, collection.name);
                              }}
                              disabled={isApplying || collection.mod_count === 0}
                            >
                              {isApplying ? (
                                <Loader2 size={14} className="animate-spin" />
                              ) : (
                                <>
                                  <RotateCcw size={14} />
                                  {t('list.item.reset_modified', 'Reset')}
                                </>
                              )}
                            </button>
                          )}
                          {onSaveChanges && (
                            <button
                              className="btn btn-sm btn-primary shrink-0 whitespace-nowrap"
                              disabled={Boolean(collection?.is_locked) || isSavingChanges}
                              onClick={(event) => {
                                event.stopPropagation();
                                onSaveChanges(rowId);
                              }}
                            >
                              {isSavingChanges ? (
                                <Loader2 size={14} className="animate-spin" />
                              ) : (
                                <Save size={14} />
                              )}
                              {t('list.item.save_changes', 'Save changes')}
                            </button>
                          )}
                        </div>
                      ) : null
                    ) : (
                      <button
                        className="btn btn-sm btn-primary shrink-0 whitespace-nowrap"
                        onClick={(e) => {
                          e.stopPropagation();
                          if (!collection) {
                            return;
                          }
                          onApply(collection.id, collection.name);
                        }}
                        disabled={
                          isApplying ||
                          !collection ||
                          collection.mod_count === 0 ||
                          isActiveBaseline
                        }
                      >
                        {isApplying ? (
                          <Loader2 size={14} className="animate-spin" />
                        ) : (
                          <>
                            <PlayCircle size={14} />
                            {t('list.item.apply', 'Apply')}
                          </>
                        )}
                      </button>
                    )}
                    {collection && (
                      <div
                        className={`dropdown dropdown-end ${openMenuId === collection.id ? 'dropdown-open' : ''}`}
                        onClick={(e) => e.stopPropagation()}
                        onPointerDown={(e) => e.stopPropagation()}
                      >
                        <button
                          type="button"
                          className="btn btn-sm btn-square btn-ghost shrink-0 text-base-content/45 hover:text-base-content"
                          aria-label={t('list.table.actions', 'Actions')}
                          aria-expanded={openMenuId === collection.id}
                          onClick={() =>
                            setOpenMenuId((current) =>
                              current === collection.id ? null : collection.id,
                            )
                          }
                        >
                          <MoreHorizontal size={16} aria-hidden="true" />
                        </button>
                        {openMenuId === collection.id && (
                          <ul className="dropdown-content menu menu-sm z-30 mt-1 w-44 rounded-lg border border-base-content/10 bg-base-100 p-1 shadow-lg">
                            {onEditShortcut && (
                              <li>
                                <button
                                  type="button"
                                  className="gap-2"
                                  onClick={() => {
                                    setOpenMenuId(null);
                                    onEditShortcut(collection.id, collection.name);
                                  }}
                                >
                                  <Keyboard size={14} aria-hidden="true" />
                                  {t('list.item.set_shortcut', 'Set shortcut')}
                                </button>
                              </li>
                            )}
                            {onToggleLock && (
                              <li>
                                <button
                                  type="button"
                                  className="gap-2"
                                  onClick={() => {
                                    setOpenMenuId(null);
                                    onToggleLock(collection.id, !collection.is_locked);
                                  }}
                                >
                                  {collection.is_locked ? (
                                    <Unlock size={14} aria-hidden="true" />
                                  ) : (
                                    <Lock size={14} aria-hidden="true" />
                                  )}
                                  {collection.is_locked
                                    ? t('preview.unlock_collection', 'Unlock')
                                    : t('preview.lock_collection', 'Lock')}
                                </button>
                              </li>
                            )}
                            <li>
                              <button
                                type="button"
                                className="gap-2 text-error hover:bg-error/10"
                                disabled={isDeleting || collection.is_locked}
                                title={
                                  collection.is_locked
                                    ? t(
                                        'preview.locked_hint',
                                        'Read-only collection: unlock before editing, replacing, or deleting',
                                      )
                                    : t('list.item.delete')
                                }
                                onClick={() => {
                                  setOpenMenuId(null);
                                  setCollectionToDelete({
                                    id: collection.id,
                                    name: collection.name,
                                  });
                                }}
                              >
                                <Trash2 size={14} aria-hidden="true" />
                                {t('list.item.delete', 'Delete collection')}
                              </button>
                            </li>
                          </ul>
                        )}
                      </div>
                    )}
                  </div>
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
      <DeleteCollectionModal
        isOpen={collectionToDelete !== null}
        collectionName={collectionToDelete?.name ?? ''}
        isDeleting={isDeleting}
        onConfirm={() => {
          if (collectionToDelete) {
            onDelete(collectionToDelete.id);
            setCollectionToDelete(null);
          }
        }}
        onCancel={() => setCollectionToDelete(null)}
      />
    </>
  );
}
