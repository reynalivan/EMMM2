import { useEffect, useMemo, useRef, useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { ExternalLink, Keyboard, Layers, RefreshCw, Search, Settings, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useAppStore } from '@/app/store';
import { commands } from '@/shared/api/tauri/bindings';
import type { ActiveKeyBinding } from '@/shared/api/tauri/bindings.gen';
import { formatAppError } from '@/shared/lib/appError';
import { isEditableTarget } from '@/shared/lib/isEditableTarget';
import {
  findSharedKeys,
  formatControlSectionLabel,
  getFieldShareSummary,
  hasSameScopeSharedBinding,
  hasSharedBinding,
  matchesBindingQuery,
} from '@/shared/lib/keybindingDisplay';
import {
  SharedKeyIndicator,
  type SharedKeyLabels,
} from '@/shared/ui/components/ui/SharedKeyIndicator';
import { KeybindEntryRow } from '@/shared/ui/components/ui/KeybindEntryRow';
import { useKeysheetStore } from '@/shared/model/keysheetStore';
import { triggerModKeybindWithFeedback } from '@/shared/lib/triggerModKeybind';
import { KeysheetInlineRebind } from './KeysheetInlineRebind';

type KeysheetModeFilter = 'all' | 'cycles' | 'conflicts';

export function KeysheetModal() {
  const { t } = useTranslation(['layout', 'common']);
  const activeGameId = useAppStore((state) => state.activeGameId);
  const setWorkspaceView = useAppStore((state) => state.setWorkspaceView);
  const setSettingsTab = useAppStore((state) => state.setSettingsTab);
  const open = useKeysheetStore((state) => state.open);
  const setOpen = useKeysheetStore((state) => state.setOpen);
  const toggleKeysheet = useKeysheetStore((state) => state.toggleKeysheet);
  const [query, setQuery] = useState('');
  const [modeFilter, setModeFilter] = useState<KeysheetModeFilter>('all');
  const [triggeringKey, setTriggeringKey] = useState<string | null>(null);
  const [rebindingRowKey, setRebindingRowKey] = useState<string | null>(null);
  const inputRef = useRef<HTMLInputElement>(null);

  const handleTriggerBinding = async (binding: string, rowKey: string) => {
    if (!activeGameId || triggeringKey) return;
    setTriggeringKey(rowKey);
    try {
      await triggerModKeybindWithFeedback(activeGameId, binding, {
        sent: t('layout:keysheet.trigger_sent', { binding }),
        focusRequired: t('layout:keysheet.trigger_focus_required', { binding }),
        failed: t('layout:keysheet.trigger_failed', { error: '{{error}}' }),
      });
    } finally {
      setTriggeringKey(null);
    }
  };

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if ((event.ctrlKey || event.metaKey) && event.shiftKey && event.key.toLowerCase() === 'm') {
        if (isEditableTarget(event.target)) return;
        event.preventDefault();
        toggleKeysheet();
      } else if (event.key === 'Escape' && open) {
        event.preventDefault();
        setOpen(false);
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [open, setOpen, toggleKeysheet]);

  useEffect(() => {
    if (!open) return;
    const id = window.requestAnimationFrame(() => inputRef.current?.focus());
    return () => window.cancelAnimationFrame(id);
  }, [open]);

  const {
    data: bindings = [],
    isFetching,
    error,
    refetch,
  } = useQuery<ActiveKeyBinding[]>({
    queryKey: ['active-keybindings', activeGameId],
    queryFn: async () => {
      if (!activeGameId) return [];
      return commands.getActiveKeybindings(activeGameId);
    },
    enabled: open && Boolean(activeGameId),
    staleTime: 10_000,
  });

  const validBindings = useMemo(
    () => (bindings ?? []).filter((entry) => Boolean(entry.key?.trim() || entry.back?.trim())),
    [bindings],
  );
  const sharedKeys = useMemo(() => findSharedKeys(validBindings), [validBindings]);
  const sharedBindingCount = useMemo(
    () => validBindings.filter((entry) => hasSharedBinding(entry, sharedKeys)).length,
    [validBindings, sharedKeys],
  );
  const sameScopeSharedCount = useMemo(
    () => validBindings.filter((entry) => hasSameScopeSharedBinding(entry, sharedKeys)).length,
    [validBindings, sharedKeys],
  );
  const sharedLabels = useMemo<SharedKeyLabels>(
    () => ({
      ariaShared: (count) => t('layout:keysheet.conflict_badge', { count }),
      ariaSameTarget: (count) => t('layout:keysheet.shared_same_target', { count }),
      hintActive: t('layout:keysheet.shared_hint_active'),
      hintSameTarget: t('layout:keysheet.shared_hint_same_target'),
      moreCount: (count) => t('layout:keysheet.shared_more', { count }),
      clickHint: t('layout:keysheet.rebind_conflict_hint'),
    }),
    [t],
  );

  const grouped = useMemo(() => {
    const normalized = query.trim().toLowerCase();
    const filtered = validBindings.filter((entry) => {
      if (!matchesBindingQuery(entry, normalized)) return false;
      if (modeFilter === 'cycles') {
        return entry.control_kind === 'key_toggle' || Boolean(entry.value_summary);
      }
      if (modeFilter === 'conflicts') {
        return hasSharedBinding(entry, sharedKeys);
      }
      return true;
    });

    const map = new Map<
      string,
      {
        modName: string;
        objectType: string | null;
        alias: string | null;
        entries: ActiveKeyBinding[];
      }
    >();
    for (const entry of filtered) {
      let group = map.get(entry.folder_path);
      if (!group) {
        group = {
          modName: entry.mod_name,
          objectType: entry.object_type,
          alias: entry.matched_alias_name,
          entries: [],
        };
        map.set(entry.folder_path, group);
      }
      group.entries.push(entry);
    }
    return [...map.entries()].sort((a, b) => a[1].modName.localeCompare(b[1].modName));
  }, [validBindings, sharedKeys, modeFilter, query]);

  if (!open) return null;

  return (
    <dialog
      open
      aria-label={t('layout:keysheet.title')}
      className="modal modal-open bg-overlay-mask backdrop-blur-sm"
      onClick={(event) => {
        if (event.target === event.currentTarget) setOpen(false);
      }}
    >
      <div className="modal-box flex max-h-[calc(100dvh-1.5rem)] w-[calc(100%-1.5rem)] max-w-2xl flex-col gap-3 border border-base-content/10 bg-base-100 p-4 shadow-none">
        <div className="flex shrink-0 items-center justify-between gap-2 border-b border-base-content/10 pb-2.5">
          <div className="flex items-center gap-2">
            <Keyboard size={16} className="text-primary" aria-hidden="true" />
            <h2 className="text-sm font-semibold">{t('layout:keysheet.title')}</h2>
            <kbd className="kbd kbd-xs font-mono">{t('layout:keysheet.shortcut')}</kbd>
          </div>
          <div className="flex items-center gap-1">
            <button
              type="button"
              className="btn btn-ghost btn-xs btn-square"
              onClick={() => void refetch()}
              disabled={isFetching || !activeGameId}
              aria-label={t('layout:keysheet.refresh')}
              title={t('layout:keysheet.refresh')}
            >
              <RefreshCw size={13} className={isFetching ? 'animate-spin' : ''} />
            </button>
            <button
              type="button"
              className="btn btn-ghost btn-xs btn-square"
              onClick={() => setOpen(false)}
              aria-label={t('common:actions.close')}
            >
              <X size={14} />
            </button>
          </div>
        </div>

        <div className="flex shrink-0 flex-wrap items-center gap-2">
          <label className="input input-sm input-bordered flex min-w-48 flex-1 items-center gap-2">
            <Search size={14} className="text-base-content/60" aria-hidden="true" />
            <input
              ref={inputRef}
              type="text"
              className="grow"
              value={query}
              onChange={(event) => setQuery(event.target.value)}
              placeholder={t('layout:keysheet.search_placeholder')}
            />
            {query && (
              <button
                type="button"
                className="btn btn-ghost btn-xs btn-circle"
                onClick={() => setQuery('')}
                aria-label={t('common:actions.clear')}
              >
                <X size={12} />
              </button>
            )}
          </label>
          {(sharedBindingCount > 0 || modeFilter === 'conflicts') && (
            <div className="join shrink-0">
              <button
                type="button"
                className={`btn btn-xs join-item ${modeFilter !== 'conflicts' ? 'btn-primary' : 'btn-ghost'}`}
                onClick={() => setModeFilter('all')}
              >
                {t('layout:keysheet.filter_all')}
              </button>
              <button
                type="button"
                className={`btn btn-xs join-item gap-1 ${
                  modeFilter === 'conflicts' ? 'btn-primary' : 'btn-ghost'
                }`}
                title={
                  sharedBindingCount > 0
                    ? t('layout:keysheet.shared_tab_tip', { sameTarget: sameScopeSharedCount })
                    : undefined
                }
                onClick={() => setModeFilter('conflicts')}
              >
                <Layers size={11} aria-hidden="true" className="opacity-75" />
                {t('layout:keysheet.filter_conflicts', { count: sharedBindingCount })}
              </button>
            </div>
          )}
        </div>

        <div className="min-h-0 flex-1 overflow-y-auto">
          {!activeGameId ? (
            <p className="py-6 text-center text-xs text-base-content/60">
              {t('layout:nav.no_game_selected')}
            </p>
          ) : error ? (
            <p className="py-6 text-center text-xs text-error" role="alert">
              {formatAppError(error)}
            </p>
          ) : grouped.length === 0 ? (
            <p className="py-6 text-center text-xs text-base-content/60">
              {isFetching ? t('common:status.loading') : t('layout:keysheet.empty')}
            </p>
          ) : (
            <div className="space-y-3">
              {grouped.map(([folderPath, group]) => (
                <section
                  key={folderPath}
                  className="rounded-lg border border-base-content/10 bg-base-200/35 px-3 py-2"
                >
                  <header className="mb-1.5 flex items-center gap-1.5 border-b border-base-content/10 pb-1">
                    <span className="truncate text-xs font-semibold text-base-content">
                      {group.modName}
                    </span>
                    {group.objectType && (
                      <span className="badge badge-xs badge-ghost shrink-0">
                        {group.objectType}
                      </span>
                    )}
                    {group.alias && (
                      <span className="badge badge-xs badge-outline shrink-0">{group.alias}</span>
                    )}
                  </header>
                  <div className="space-y-1">
                    {group.entries.map((entry, idx) => {
                      const keyShare = getFieldShareSummary(entry, entry.key, sharedKeys);
                      const backShare = getFieldShareSummary(entry, entry.back, sharedKeys);
                      const rowKey = `${folderPath}:${entry.section_name}:${idx}`;
                      const isRebinding = rebindingRowKey === rowKey;
                      return (
                        <KeybindEntryRow
                          key={`${entry.section_name}:${idx}`}
                          controlLabel={formatControlSectionLabel(entry.section_name)}
                          controlTitle={entry.section_name}
                          summary={entry.value_summary}
                          keyBinding={entry.key}
                          backBinding={entry.back}
                          keySlotOverride={
                            isRebinding && activeGameId ? (
                              <KeysheetInlineRebind
                                gameId={activeGameId}
                                binding={entry}
                                onClose={() => setRebindingRowKey(null)}
                              />
                            ) : undefined
                          }
                          keyShareSlot={
                            !isRebinding && keyShare ? (
                              <SharedKeyIndicator
                                summary={keyShare}
                                labels={sharedLabels}
                                showCount={modeFilter === 'conflicts'}
                                onClick={
                                  activeGameId && entry.key?.trim()
                                    ? () => setRebindingRowKey(isRebinding ? null : rowKey)
                                    : undefined
                                }
                              />
                            ) : undefined
                          }
                          backShareSlot={
                            backShare ? (
                              <SharedKeyIndicator
                                summary={backShare}
                                labels={sharedLabels}
                                showCount={modeFilter === 'conflicts'}
                              />
                            ) : undefined
                          }
                          triggerDisabled={triggeringKey !== null || !activeGameId}
                          triggerTitle={(binding) =>
                            t('layout:keysheet.trigger_binding', { binding })
                          }
                          onTriggerKey={
                            activeGameId
                              ? (binding, role) =>
                                  void handleTriggerBinding(
                                    binding,
                                    `${folderPath}:${entry.section_name}:${idx}:${role}`,
                                  )
                              : undefined
                          }
                        />
                      );
                    })}
                  </div>
                </section>
              ))}
            </div>
          )}
        </div>

        <footer className="flex shrink-0 flex-wrap items-center justify-end gap-2 border-t border-base-content/10 pt-2">
          <button
            type="button"
            className="btn btn-ghost btn-xs gap-1"
            onClick={() => {
              setWorkspaceView('dashboard');
              setOpen(false);
            }}
          >
            <ExternalLink size={12} aria-hidden="true" />
            {t('layout:keysheet.open_dashboard')}
          </button>
          <button
            type="button"
            className="btn btn-ghost btn-xs gap-1"
            onClick={() => {
              setSettingsTab('hotkeys');
              setWorkspaceView('settings');
              setOpen(false);
            }}
          >
            <Settings size={12} aria-hidden="true" />
            {t('layout:keysheet.open_settings')}
          </button>
        </footer>
      </div>
    </dialog>
  );
}
