/**
 * AutoSetupModal — allows users to batch create objects from the MasterDB.
 * Used in the empty state of the ObjectList.
 */

import { useState, useMemo, useEffect, useRef } from 'react';
import { X, CheckSquare, Square, Download } from 'lucide-react';
import { useQueryClient } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import { useMasterDb } from '../hooks/useObjectQueries';
import { useCreateObject } from '@/features/workspace-runtime';
import { useActiveGame } from '@/entities/game';
import { toast } from '@/shared/ui/toast';
import type { JsonValue } from '@/entities/game-object';
import { getFileUrl } from '@/shared/lib/utils';
import { publishRuntimeDescriptor } from '@/shared/lib/queryRefresh';
import { buildRuntimeMutationDescriptor } from '@/features/workspace-runtime';
import { type DbEntryFull, mapToUiFormat } from '../hooks/useMasterDbSync';
import { useDialogSync } from '@/shared/lib/hooks/useDialogSync';

interface AutoSetupModalProps {
  open: boolean;
  onClose: () => void;
}

export default function AutoSetupModal({ open, onClose }: AutoSetupModalProps) {
  const { t } = useTranslation(['objects', 'common']);
  const { activeGame } = useActiveGame();
  const { data: dbEntriesRaw, isLoading: isDbLoading } = useMasterDb();
  const createObject = useCreateObject({ publishOnSuccess: false });
  const queryClient = useQueryClient();

  const [search, setSearch] = useState('');
  const [selectedNames, setSelectedNames] = useState<Set<string>>(new Set());
  const [isCreating, setIsCreating] = useState(false);
  const [progress, setProgress] = useState(0);
  const dialogRef = useRef<HTMLDialogElement>(null);

  // Process MasterDB into UI format
  const dbEntries = useMemo<DbEntryFull[]>(() => {
    if (!dbEntriesRaw) return [];
    return mapToUiFormat(dbEntriesRaw);
  }, [dbEntriesRaw]);

  // Filter entries based on search
  const filteredEntries = useMemo(() => {
    if (!search.trim()) return dbEntries;
    const q = search.toLowerCase();
    return dbEntries.filter(
      (entry) =>
        entry.name.toLowerCase().includes(q) ||
        (entry.aliases && entry.aliases.some((t) => t.toLowerCase().includes(q))),
    );
  }, [dbEntries, search]);

  const allEntryNames = useMemo(() => dbEntries.map((entry) => entry.name), [dbEntries]);

  // Reset transient state when modal closes or active game changes
  useEffect(() => {
    if (!open) {
      setSelectedNames(new Set());
      setSearch('');
      setProgress(0);
    }
  }, [open, activeGame?.id]);

  // Default: check all entries when modal opens or dbEntries changes (if empty)
  useEffect(() => {
    if (!open || allEntryNames.length === 0) {
      return;
    }

    setSelectedNames((currentSelection) => {
      if (currentSelection.size > 0) {
        return currentSelection;
      }

      return new Set(allEntryNames);
    });
  }, [allEntryNames, open]);

  useDialogSync(dialogRef, open && Boolean(activeGame));

  if (!open || !activeGame) return null;

  const isAllSelected =
    filteredEntries.length > 0 && filteredEntries.every((entry) => selectedNames.has(entry.name));

  const handleToggleAll = () => {
    const next = new Set(selectedNames);
    if (isAllSelected) {
      for (const entry of filteredEntries) {
        next.delete(entry.name);
      }
    } else {
      for (const entry of filteredEntries) {
        next.add(entry.name);
      }
    }
    setSelectedNames(next);
  };

  const handleToggleEntry = (name: string) => {
    const next = new Set(selectedNames);
    if (next.has(name)) {
      next.delete(name);
    } else {
      next.add(name);
    }
    setSelectedNames(next);
  };

  const handleCreate = async () => {
    if (selectedNames.size === 0) return;

    setIsCreating(true);
    setProgress(0);
    const entriesToCreate = dbEntries.filter((e) => selectedNames.has(e.name));

    let successCount = 0;
    let failCount = 0;

    try {
      for (let i = 0; i < entriesToCreate.length; i++) {
        const entry = entriesToCreate[i];
        try {
          await createObject.mutateAsync({
            game_id: activeGame.id,
            name: entry.name,
            folder_path: entry.folder_path ?? null,
            object_type: entry.object_type,
            sub_category: null,
            status: 1,
            metadata: (entry.metadata ?? null) as JsonValue,
            thumbnail_url: (entry.thumbnail_path as string | null) ?? null,
            hash_db: null,
            custom_skins: null,
          });
          successCount++;
        } catch (err) {
          console.warn(`Failed to create object ${entry.name}:`, err);
          // Continue loop even on failure (e.g., duplicates)
          failCount++;
        }
        setProgress(i + 1);
      }

      if (failCount > 0) {
        toast.warning(
          t('auto_setup_modal.toast_partial', {
            successCount,
            failCount,
          }),
        );
      } else {
        toast.success(t('auto_setup_modal.toast_success', { count: successCount }));
      }

      onClose();
      // Reset state after closing
      setSelectedNames(new Set());
      setSearch('');
    } finally {
      void publishRuntimeDescriptor(
        queryClient,
        buildRuntimeMutationDescriptor('workspaceStructure'),
        'active',
      );
      setIsCreating(false);
    }
  };

  const handleClose = () => {
    if (isCreating) return;
    setSelectedNames(new Set());
    setSearch('');
    onClose();
  };

  return (
    <dialog
      ref={dialogRef}
      className="modal modal-bottom sm:modal-middle"
      aria-labelledby="auto-setup-title"
      onCancel={(event) => {
        if (isCreating) {
          event.preventDefault();
        }
      }}
      onClose={handleClose}
    >
      <div className="modal-box relative flex max-h-[90vh] w-11/12 max-w-4xl flex-col overflow-hidden border border-base-content/10 bg-base-100 p-4 shadow-none">
        <button
          className="btn btn-sm btn-circle btn-ghost absolute right-4 top-4"
          onClick={handleClose}
          disabled={isCreating}
          aria-label={t('common:actions.close')}
        >
          <X size={20} />
        </button>

        <h3 id="auto-setup-title" className="mb-2 text-lg font-medium">
          {t('auto_setup_modal.title')}
        </h3>
        <p className="text-sm text-base-content/60 mb-4">
          {t('auto_setup_modal.description', { gameName: activeGame.name })}
        </p>

        {isDbLoading ? (
          <div className="flex-1 flex flex-col items-center justify-center py-20">
            <span className="loading loading-spinner text-primary w-10"></span>
            <p className="mt-4 text-base-content/60">{t('auto_setup_modal.loading')}</p>
          </div>
        ) : (
          <>
            {/* Toolbar */}
            <div className="flex items-center gap-4 mb-4">
              <input
                type="text"
                placeholder={t('auto_setup_modal.search_placeholder')}
                className="input input-sm input-bordered w-full max-w-xs focus:border-primary"
                value={search}
                onChange={(e) => setSearch(e.target.value)}
                disabled={isCreating}
              />
              <button
                className="btn btn-sm btn-ghost gap-2"
                onClick={handleToggleAll}
                disabled={isCreating || filteredEntries.length === 0}
              >
                {isAllSelected ? <Square size={16} /> : <CheckSquare size={16} />}
                {isAllSelected
                  ? t('auto_setup_modal.deselect_all')
                  : t('auto_setup_modal.select_all')}
              </button>
              <span className="text-sm font-medium text-base-content/70 ml-auto">
                {t('auto_setup_modal.selection_status', {
                  selected: selectedNames.size,
                  total: filteredEntries.length,
                })}
              </span>
            </div>

            {/* List Container */}
            <div className="flex-1 overflow-y-auto min-h-0 border border-base-300 rounded-lg bg-base-200/50 p-2">
              {filteredEntries.length === 0 ? (
                <div className="h-full flex items-center justify-center text-base-content/40">
                  {t('auto_setup_modal.no_results', { query: search })}
                </div>
              ) : (
                <div className="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-3 gap-2">
                  {filteredEntries.map((entry) => {
                    const isSelected = selectedNames.has(entry.name);
                    const thumbUrl = entry.thumbnail_path
                      ? getFileUrl(entry.thumbnail_path)
                      : undefined;

                    return (
                      <label
                        key={entry.name}
                        className={`flex cursor-pointer select-none items-center gap-3 rounded-lg border p-2 transition-[background-color,border-color,opacity] duration-150 ${
                          isSelected
                            ? 'border-primary bg-primary/10 shadow-sm'
                            : 'border-base-300 bg-base-100 hover:border-base-content/20'
                        } ${isCreating ? 'opacity-50 pointer-events-none' : ''}`}
                      >
                        <input
                          type="checkbox"
                          className="checkbox checkbox-primary checkbox-sm shrink-0"
                          checked={isSelected}
                          onChange={() => handleToggleEntry(entry.name)}
                          disabled={isCreating}
                        />
                        <div className="avatar">
                          <div className="w-10 h-10 rounded-md bg-base-300 shrink-0 object-cover">
                            {thumbUrl ? (
                              <img
                                src={thumbUrl}
                                alt={entry.name}
                                loading="lazy"
                                decoding="async"
                              />
                            ) : (
                              <div className="w-full h-full flex items-center justify-center text-xs opacity-30">
                                {t('auto_setup_modal.no_thumbnail')}
                              </div>
                            )}
                          </div>
                        </div>
                        <div className="flex-1 min-w-0 flex flex-col">
                          <span className="font-semibold text-sm truncate" title={entry.name}>
                            {entry.name}
                          </span>
                          <div className="flex flex-wrap gap-1 mt-0.5">
                            <span className="badge badge-outline h-5 px-1.5 text-xs">
                              {entry.object_type}
                            </span>
                            {!!entry.metadata?.rarity && (
                              <span className="badge badge-ghost h-5 border-warning/30 px-1.5 text-xs text-warning">
                                {String(entry.metadata.rarity).replace('-Star', '★')}
                              </span>
                            )}
                          </div>
                        </div>
                      </label>
                    );
                  })}
                </div>
              )}
            </div>

            {/* Footer / Actions */}
            <div className="mt-4 flex flex-col gap-2">
              {isCreating && (
                <div className="w-full bg-base-300 rounded-full h-2.5 overflow-hidden">
                  <div
                    className="h-2.5 rounded-full bg-primary transition-[width] duration-150 ease-out"
                    style={{ width: `${(progress / Math.max(1, selectedNames.size)) * 100}%` }}
                  ></div>
                </div>
              )}
              <div className="flex justify-end gap-2">
                <button className="btn" onClick={handleClose} disabled={isCreating}>
                  {t('common:actions.cancel')}
                </button>
                <button
                  className="btn btn-primary gap-2 min-w-35"
                  onClick={handleCreate}
                  disabled={selectedNames.size === 0 || isCreating}
                >
                  {isCreating ? (
                    <>
                      <span className="loading loading-spinner loading-sm"></span>
                      {progress} / {selectedNames.size}
                    </>
                  ) : (
                    <>
                      <Download size={16} />
                      {t('auto_setup_modal.add_selected')}
                    </>
                  )}
                </button>
              </div>
            </div>
          </>
        )}
      </div>
      <form method="dialog" className="modal-backdrop bg-base-300/60">
        <button onClick={handleClose} disabled={isCreating}>
          {t('common:actions.close')}
        </button>
      </form>
    </dialog>
  );
}
