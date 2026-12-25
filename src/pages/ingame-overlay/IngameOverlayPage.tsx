import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { listen } from '@tauri-apps/api/event';
import {
  CheckCircle2,
  Circle,
  Filter,
  GalleryHorizontalEnd,
  Info,
  Keyboard,
  LayoutGrid,
  Pin,
  PinOff,
  RefreshCw,
  ShieldCheck,
  X,
} from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { commands, type WorkspaceExplorerNode } from '@/shared/api/tauri/bindings';
import type {
  OverlayBootstrapDto,
  OverlayKeybindsDto,
  WorkspaceObjectNode,
} from '@/shared/api/tauri/bindings.gen';
import { InputGlyph } from '@/shared/ui/components/InputGlyph';
import { formatAppError } from '@/shared/lib/appError';
import { OverlayFocusedDetails } from './components/OverlayFocusedDetails';
import { OverlayKeybindsPanel } from './components/OverlayKeybindsPanel';
import { OverlayModCarousel } from './components/OverlayModCarousel';
import { OverlayQuickPicker } from './components/OverlayQuickPicker';
import {
  useOverlayInputEvents,
  useOverlayWindowBoundsPersistence,
} from './hooks/useOverlayInputEvents';

const OVERLAY_SESSION_KEY = 'emmm.overlay.session.v1';

function readOverlaySession(): {
  selectedObjectPath: string | null;
  query: string;
  activeOnly: boolean;
} {
  try {
    const raw = window.sessionStorage.getItem(OVERLAY_SESSION_KEY);
    if (!raw) return { selectedObjectPath: null, query: '', activeOnly: false };
    const parsed = JSON.parse(raw) as Partial<{
      selectedObjectPath: string | null;
      query: string;
      activeOnly: boolean;
    }>;
    return {
      selectedObjectPath:
        typeof parsed.selectedObjectPath === 'string' ? parsed.selectedObjectPath : null,
      query: typeof parsed.query === 'string' ? parsed.query : '',
      activeOnly: Boolean(parsed.activeOnly),
    };
  } catch {
    return { selectedObjectPath: null, query: '', activeOnly: false };
  }
}

export default function IngameOverlayPage() {
  const { t, i18n } = useTranslation(['settings', 'common']);
  const [bootstrap, setBootstrap] = useState<OverlayBootstrapDto | null>(null);
  const [objects, setObjects] = useState<WorkspaceObjectNode[]>([]);
  const initialSession = useMemo(() => readOverlaySession(), []);
  const [selectedObjectPath, setSelectedObjectPath] = useState<string | null>(
    initialSession.selectedObjectPath,
  );
  const selectedObjectPathRef = useRef<string | null>(initialSession.selectedObjectPath);
  const [mods, setMods] = useState<WorkspaceExplorerNode[]>([]);
  const [activeOnly, setActiveOnly] = useState(initialSession.activeOnly);
  const [query, setQuery] = useState(initialSession.query);
  const [focusIdx, setFocusIdx] = useState(0);
  const [busyPath, setBusyPath] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [showDetails, setShowDetails] = useState(false);
  const [activeTab, setActiveTab] = useState<'mods' | 'keybinds'>('mods');
  const [showAllKeybindObjects, setShowAllKeybindObjects] = useState(false);
  const [conflictsOnlyKeybinds, setConflictsOnlyKeybinds] = useState(false);
  const [overlayKeybinds, setOverlayKeybinds] = useState<OverlayKeybindsDto | null>(null);
  const [keybindsLoading, setKeybindsLoading] = useState(false);
  const [keybindsError, setKeybindsError] = useState<string | null>(null);
  const [focusedReadme, setFocusedReadme] = useState<string | null>(null);
  const [focusedNote, setFocusedNote] = useState<string | null>(null);
  const [isPinned, setIsPinned] = useState(true);
  const [pickerMode, setPickerMode] = useState(false);
  const [pickerBusy, setPickerBusy] = useState(false);
  const [layoutMode, setLayoutMode] = useState<'compact_grid' | 'carousel'>('compact_grid');
  const pinInitializedRef = useRef(false);
  const workspaceRequestSeqRef = useRef(0);
  const keybindsRequestSeqRef = useRef(0);

  useEffect(() => {
    try {
      window.sessionStorage.setItem(
        OVERLAY_SESSION_KEY,
        JSON.stringify({ selectedObjectPath, query, activeOnly }),
      );
    } catch {
      // Ignore storage quota errors inside overlay webview.
    }
  }, [selectedObjectPath, query, activeOnly]);

  useEffect(() => {
    selectedObjectPathRef.current = selectedObjectPath;
  }, [selectedObjectPath]);

  const loadWorkspace = useCallback(async (gameId: string, objectPath: string | null) => {
    const seq = ++workspaceRequestSeqRef.current;
    try {
      const view = await commands.getWorkspaceStructure({
        filter: {
          game_id: gameId,
          search_query: null,
          object_type: null,
          meta_filters: null,
          sort_by: 'name',
          status_filter: null,
        },
        selected_object_folder_path: objectPath,
        explorer_sub_path: null,
      });
      if (seq !== workspaceRequestSeqRef.current) return;
      setObjects(view.objects);
      const effectivePath =
        objectPath ??
        view.selection.selected_object_folder_path ??
        view.objects[0]?.folder_path ??
        null;
      if (effectivePath !== objectPath) {
        selectedObjectPathRef.current = effectivePath;
        setSelectedObjectPath(effectivePath);
      }
      setMods(view.explorer.children.filter((n) => n.is_directory));
      setError(null);
    } catch (err) {
      if (seq !== workspaceRequestSeqRef.current) return;
      setError(formatAppError(err));
    }
  }, []);

  const refreshBootstrap = useCallback(async () => {
    try {
      const state = await commands.getOverlayState();
      setBootstrap((prev) => {
        if (prev && prev.active_game_id !== state.active_game_id) {
          selectedObjectPathRef.current = null;
          setSelectedObjectPath(null);
        }
        return state;
      });
      if (!pinInitializedRef.current && typeof state.overlay.auto_pin === 'boolean') {
        pinInitializedRef.current = true;
        setIsPinned(state.overlay.auto_pin);
      }
      if (
        state.overlay.layout_mode === 'carousel' ||
        state.overlay.layout_mode === 'compact_grid'
      ) {
        setLayoutMode(state.overlay.layout_mode);
      }
      if (typeof state.picker_mode === 'boolean') {
        setPickerMode(state.picker_mode);
      }
      if (state.theme) {
        document.documentElement.setAttribute('data-theme', state.theme);
      }
      if (state.language && i18n.language !== state.language) {
        void i18n.changeLanguage(state.language);
      }
      if (!state.active_game_id) {
        setObjects([]);
        setMods([]);
      }
    } catch (err) {
      setError(formatAppError(err));
    }
  }, [i18n]);

  useEffect(() => {
    void refreshBootstrap();
  }, [refreshBootstrap]);

  useEffect(() => {
    if (!bootstrap?.active_game_id) return;
    void loadWorkspace(bootstrap.active_game_id, selectedObjectPath);
  }, [bootstrap?.active_game_id, selectedObjectPath, loadWorkspace]);

  useOverlayWindowBoundsPersistence();

  const safeModeActive = bootstrap?.safe_mode_active ?? false;

  const loadOverlayKeybinds = useCallback(async (gameId: string) => {
    if (typeof commands.getOverlayKeybinds !== 'function') {
      setOverlayKeybinds(null);
      return;
    }
    const seq = ++keybindsRequestSeqRef.current;
    setKeybindsLoading(true);
    setKeybindsError(null);
    try {
      const data = await commands.getOverlayKeybinds(gameId);
      if (seq !== keybindsRequestSeqRef.current) return;
      setOverlayKeybinds(data);
    } catch (err) {
      if (seq !== keybindsRequestSeqRef.current) return;
      setKeybindsError(formatAppError(err));
    } finally {
      if (seq === keybindsRequestSeqRef.current) {
        setKeybindsLoading(false);
      }
    }
  }, []);

  useEffect(() => {
    if (!bootstrap?.active_game_id || activeTab !== 'keybinds') return;
    void loadOverlayKeybinds(bootstrap.active_game_id);
  }, [bootstrap?.active_game_id, activeTab, loadOverlayKeybinds]);

  useEffect(() => {
    const activeGameId = bootstrap?.active_game_id;
    if (!activeGameId || activeTab !== 'keybinds') return;
    let active = true;
    let unlisten: (() => void) | undefined;
    void listen<{ gameId?: string }>('overlay:keybinds_changed', (event) => {
      if (!active) return;
      if (!event.payload?.gameId || event.payload.gameId === activeGameId) {
        void loadOverlayKeybinds(activeGameId);
      }
    })
      .then((fn) => {
        if (!active) {
          fn();
          return;
        }
        unlisten = fn;
      })
      .catch(() => undefined);
    return () => {
      active = false;
      unlisten?.();
    };
  }, [bootstrap?.active_game_id, activeTab, loadOverlayKeybinds]);

  const scopedKeybindObjects = useMemo(() => {
    const items = overlayKeybinds?.objects ?? [];
    return items.filter((obj) => {
      if (showAllKeybindObjects || !selectedObjectPath) return true;
      return obj.object_folder_path === selectedObjectPath;
    });
  }, [overlayKeybinds, selectedObjectPath, showAllKeybindObjects]);

  const totalKeybindConflicts = useMemo(
    () => scopedKeybindObjects.reduce((sum, obj) => sum + obj.conflict_count, 0),
    [scopedKeybindObjects],
  );

  const filteredKeybindObjects = useMemo(() => {
    const normalizedQuery = query.trim().toLowerCase();
    return scopedKeybindObjects
      .map((obj) => {
        const entries = obj.entries.filter((entry) => {
          if (conflictsOnlyKeybinds && !entry.is_conflict) return false;
          if (!normalizedQuery) return true;
          return (
            entry.mod_name.toLowerCase().includes(normalizedQuery) ||
            entry.control_label.toLowerCase().includes(normalizedQuery) ||
            entry.section_name.toLowerCase().includes(normalizedQuery) ||
            (entry.key ?? '').toLowerCase().includes(normalizedQuery) ||
            (entry.back ?? '').toLowerCase().includes(normalizedQuery) ||
            (entry.cycle_summary ?? '').toLowerCase().includes(normalizedQuery)
          );
        });
        return { ...obj, entries };
      })
      .filter((obj) => obj.entries.length > 0);
  }, [scopedKeybindObjects, query, conflictsOnlyKeybinds]);

  const visibleMods = useMemo(() => {
    const lower = query.trim().toLowerCase();
    return mods.filter((m) => {
      if (safeModeActive && (!m.is_safe || !m.is_safety_classified)) return false;
      if (activeOnly && !m.is_enabled) return false;
      if (lower && !m.display_name.toLowerCase().includes(lower)) return false;
      return true;
    });
  }, [mods, safeModeActive, activeOnly, query]);

  useEffect(() => {
    setFocusIdx((prev) => Math.min(prev, Math.max(visibleMods.length - 1, 0)));
  }, [visibleMods.length]);

  const handleToggleMod = useCallback(
    async (mod: WorkspaceExplorerNode) => {
      const gameId = bootstrap?.active_game_id;
      if (!gameId || busyPath || !mod.capabilities.can_toggle) return;
      setBusyPath(mod.path);
      try {
        await commands.bulkToggleMods(
          gameId,
          [mod.path],
          !mod.is_enabled,
          `overlay-${Date.now()}`,
          null,
          null,
          null,
        );
        await loadWorkspace(gameId, selectedObjectPathRef.current);
        if (activeTab === 'keybinds') {
          void loadOverlayKeybinds(gameId);
        }
      } catch (err) {
        setError(formatAppError(err));
      } finally {
        setBusyPath(null);
      }
    },
    [activeTab, bootstrap?.active_game_id, busyPath, loadOverlayKeybinds, loadWorkspace],
  );

  const cycleObject = useCallback(
    (delta: number) => {
      if (objects.length === 0) return;
      const idx = objects.findIndex((o) => o.folder_path === selectedObjectPath);
      const next = (idx + delta + objects.length) % objects.length;
      setSelectedObjectPath(objects[next].folder_path);
      setFocusIdx(0);
    },
    [objects, selectedObjectPath],
  );

  const focusedMod = visibleMods[focusIdx] ?? null;

  useEffect(() => {
    if (!showDetails || !bootstrap?.active_game_id || !focusedMod) {
      setFocusedReadme(null);
      setFocusedNote(null);
      return;
    }
    let active = true;
    const gameId = bootstrap.active_game_id;
    const modPath = focusedMod.path;
    if (typeof commands.readModReadmeSnippet === 'function') {
      void commands
        .readModReadmeSnippet(gameId, modPath)
        .then((snippet) => {
          if (active) setFocusedReadme(snippet ?? null);
        })
        .catch(() => {
          if (active) setFocusedReadme(null);
        });
    }
    if (typeof commands.getModQuickMetaCmd === 'function') {
      void commands
        .getModQuickMetaCmd(gameId, modPath)
        .then((meta) => {
          if (active) setFocusedNote(meta?.personal_note ?? null);
        })
        .catch(() => {
          if (active) setFocusedNote(null);
        });
    }
    return () => {
      active = false;
    };
  }, [showDetails, bootstrap?.active_game_id, focusedMod]);

  const handleOverlayHidden = useCallback(() => {
    workspaceRequestSeqRef.current += 1;
    keybindsRequestSeqRef.current += 1;
    setFocusedReadme(null);
    setFocusedNote(null);
    setOverlayKeybinds(null);
    setError(null);
    setKeybindsError(null);
  }, []);

  const handleToggleLayoutMode = useCallback(async () => {
    const nextMode: 'compact_grid' | 'carousel' =
      layoutMode === 'carousel' ? 'compact_grid' : 'carousel';
    setLayoutMode(nextMode);
    if (typeof commands.setOverlayLayoutMode === 'function') {
      try {
        await commands.setOverlayLayoutMode(nextMode);
      } catch (err) {
        setError(formatAppError(err));
      }
    }
  }, [layoutMode]);

  const handleSelectPickerGame = useCallback(async (gameId: string) => {
    if (typeof commands.selectOverlayGame !== 'function') return;
    setPickerBusy(true);
    try {
      const next = await commands.selectOverlayGame(gameId);
      setBootstrap(next);
      setPickerMode(false);
      selectedObjectPathRef.current = null;
      setSelectedObjectPath(null);
    } catch (err) {
      setError(formatAppError(err));
    } finally {
      setPickerBusy(false);
    }
  }, []);

  const handleOpenMainWindow = useCallback(async () => {
    if (typeof commands.focusMainWindowFromOverlay === 'function') {
      await commands.focusMainWindowFromOverlay();
    }
  }, []);

  const handleResetPosition = useCallback(async () => {
    if (typeof commands.resetOverlayPosition === 'function') {
      await commands.resetOverlayPosition();
    }
  }, []);

  const { inputDevice } = useOverlayInputEvents({
    activeTab,
    layoutMode,
    isPinned,
    pickerMode,
    visibleMods,
    focusIdx,
    activeGameId: bootstrap?.active_game_id ?? null,
    selectedObjectPathRef,
    handleToggleMod,
    cycleObject,
    refreshBootstrap,
    loadWorkspace,
    loadOverlayKeybinds,
    onOverlayHidden: handleOverlayHidden,
    setPickerMode,
    setActiveTab,
    setActiveOnly,
    setConflictsOnlyKeybinds,
    setShowAllKeybindObjects,
    setShowDetails,
    setFocusIdx,
  });

  const isGamepad = inputDevice === 'gamepad';
  const glyphStyle = isGamepad ? 'xbox' : 'keyboard';

  return (
    <div className="flex h-screen flex-col overflow-hidden border border-base-content/15 bg-base-100/95 text-base-content backdrop-blur-md">
      <div
        data-tauri-drag-region
        className="flex h-11 shrink-0 items-center justify-between gap-2 border-b border-base-content/10 bg-base-200/80 px-3"
      >
        <div className="flex items-center gap-2 min-w-0">
          <span className="truncate text-sm font-semibold">
            {bootstrap?.active_game_name ?? 'EMMM Overlay'}
          </span>
          {safeModeActive && (
            <span className="badge badge-success badge-xs gap-1">
              <ShieldCheck size={10} />
              {t('settings:overlay_gamepad.hints.safe')}
            </span>
          )}
        </div>
        <div className="flex items-center gap-1.5">
          {activeTab === 'mods' && !pickerMode && (
            <>
              <button
                type="button"
                className={`btn btn-xs gap-1 ${activeOnly ? 'btn-primary' : 'btn-ghost'}`}
                onClick={() => setActiveOnly((v) => !v)}
              >
                <Filter size={12} />
                {t('settings:overlay_gamepad.hints.active')}
              </button>
              <button
                type="button"
                className="btn btn-xs btn-ghost gap-1"
                title={
                  layoutMode === 'carousel'
                    ? t('settings:overlay_gamepad.layout.compact_grid', 'Compact Grid')
                    : t('settings:overlay_gamepad.layout.carousel', 'Carousel')
                }
                aria-label={
                  layoutMode === 'carousel'
                    ? t('settings:overlay_gamepad.layout.compact_grid', 'Compact Grid')
                    : t('settings:overlay_gamepad.layout.carousel', 'Carousel')
                }
                onClick={() => void handleToggleLayoutMode()}
              >
                {layoutMode === 'carousel' ? (
                  <LayoutGrid size={12} />
                ) : (
                  <GalleryHorizontalEnd size={12} />
                )}
              </button>
              <button
                type="button"
                className={`btn btn-xs gap-1 ${showDetails ? 'btn-accent' : 'btn-ghost'}`}
                onClick={() => setShowDetails((prev) => !prev)}
              >
                <Info size={12} />
                {t('settings:overlay_gamepad.hints.info', 'Info')}
              </button>
            </>
          )}
          <button
            type="button"
            className={`btn btn-xs btn-square ${isPinned ? 'btn-primary' : 'btn-ghost'}`}
            title={
              isPinned
                ? t('settings:overlay_gamepad.hints.unpin', 'Unpin overlay (hide on blur)')
                : t('settings:overlay_gamepad.hints.pin', 'Pin overlay (stay visible)')
            }
            aria-label={
              isPinned
                ? t('settings:overlay_gamepad.hints.unpin', 'Unpin overlay (hide on blur)')
                : t('settings:overlay_gamepad.hints.pin', 'Pin overlay (stay visible)')
            }
            onClick={() => setIsPinned((prev) => !prev)}
          >
            {isPinned ? <Pin size={12} /> : <PinOff size={12} />}
          </button>
          <button
            type="button"
            className="btn btn-xs gap-1 btn-ghost"
            onClick={() => void commands.reloadGameConfigConfirmed()}
          >
            <RefreshCw size={12} />
            {t('settings:overlay_gamepad.hints.reload')}
          </button>
          <button
            type="button"
            className="btn btn-ghost btn-xs btn-square"
            aria-label={t('common:actions.close')}
            onClick={() => void commands.hideIngameOverlay()}
          >
            <X size={14} />
          </button>
        </div>
      </div>

      {pickerMode ? (
        <OverlayQuickPicker
          games={bootstrap?.games ?? []}
          activeGameId={bootstrap?.active_game_id ?? null}
          busy={pickerBusy}
          onSelectGame={(id) => void handleSelectPickerGame(id)}
          onOpenMainWindow={() => void handleOpenMainWindow()}
          onResetPosition={() => void handleResetPosition()}
        />
      ) : (
        <div className="flex min-h-0 flex-1 overflow-hidden">
          <aside className="w-48 shrink-0 overflow-y-auto border-r border-base-content/10 bg-base-200/40 p-2 space-y-1">
            {objects.map((obj) => {
              const isSelected =
                obj.folder_path === selectedObjectPath &&
                (activeTab === 'mods' || !showAllKeybindObjects);
              return (
                <button
                  key={obj.id}
                  type="button"
                  onClick={() => {
                    setSelectedObjectPath(obj.folder_path);
                    setShowAllKeybindObjects(false);
                    setFocusIdx(0);
                  }}
                  className={`flex w-full items-center justify-between rounded-lg px-2.5 py-1.5 text-left text-xs transition-colors ${
                    isSelected
                      ? 'bg-primary/20 font-semibold text-primary'
                      : 'text-base-content/75 hover:bg-base-300/60'
                  }`}
                >
                  <span className="truncate">{obj.display_name}</span>
                  <span className="font-mono text-[10px] opacity-65 tabular-nums">
                    {safeModeActive ? obj.safe_mod_count : obj.mod_count}
                  </span>
                </button>
              );
            })}
          </aside>

          <main className="flex min-w-0 flex-1 flex-col p-3 gap-2">
            <div className="flex items-center gap-2">
              <div
                role="tablist"
                aria-label={t('settings:overlay_gamepad.tabs.keybinds')}
                className="join shrink-0 border border-base-content/10"
              >
                <button
                  type="button"
                  role="tab"
                  aria-selected={activeTab === 'mods'}
                  onClick={() => setActiveTab('mods')}
                  className={`btn btn-xs join-item ${
                    activeTab === 'mods' ? 'btn-primary' : 'btn-ghost'
                  }`}
                >
                  {t('settings:overlay_gamepad.tabs.mods')}
                </button>
                <button
                  type="button"
                  role="tab"
                  aria-selected={activeTab === 'keybinds'}
                  onClick={() => setActiveTab('keybinds')}
                  className={`btn btn-xs join-item gap-1 ${
                    activeTab === 'keybinds' ? 'btn-primary' : 'btn-ghost'
                  }`}
                >
                  <Keyboard size={11} />
                  {t('settings:overlay_gamepad.tabs.keybinds')}
                </button>
              </div>
              <input
                type="search"
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                placeholder={
                  activeTab === 'keybinds'
                    ? t('settings:overlay_gamepad.keybinds_tab.search_placeholder')
                    : t('common:actions.search', 'Search mods...')
                }
                className="input input-bordered input-xs flex-1 min-w-0"
              />
              {activeTab === 'keybinds' && (
                <div className="flex items-center gap-1.5 shrink-0">
                  <button
                    type="button"
                    className={`btn btn-xs ${
                      conflictsOnlyKeybinds
                        ? 'btn-warning'
                        : totalKeybindConflicts > 0
                          ? 'btn-ghost border border-warning/40 text-warning'
                          : 'btn-ghost border border-base-content/15'
                    }`}
                    onClick={() => setConflictsOnlyKeybinds((prev) => !prev)}
                  >
                    {t('settings:overlay_gamepad.keybinds_tab.conflicts_only', {
                      count: totalKeybindConflicts,
                    })}
                  </button>
                  <button
                    type="button"
                    className={`btn btn-xs ${
                      showAllKeybindObjects
                        ? 'btn-secondary'
                        : 'btn-ghost border border-base-content/15'
                    }`}
                    onClick={() => setShowAllKeybindObjects((prev) => !prev)}
                  >
                    {t('settings:overlay_gamepad.keybinds_tab.all_objects')}
                  </button>
                </div>
              )}
            </div>

            {error && <p className="text-xs text-error">{error}</p>}
            {activeTab === 'keybinds' && keybindsError && (
              <p className="text-xs text-error">{keybindsError}</p>
            )}

            {!bootstrap?.active_game_id ? (
              <p className="py-8 text-center text-xs text-base-content/55">
                {t('settings:overlay_gamepad.hints.no_game')}
              </p>
            ) : activeTab === 'keybinds' ? (
              <OverlayKeybindsPanel
                loading={keybindsLoading}
                objects={filteredKeybindObjects}
                onError={setError}
              />
            ) : layoutMode === 'carousel' ? (
              <OverlayModCarousel
                mods={visibleMods}
                focusIdx={focusIdx}
                busyPath={busyPath}
                onFocusChange={setFocusIdx}
                onToggleMod={(mod) => void handleToggleMod(mod)}
              />
            ) : (
              <div className="flex-1 overflow-y-auto space-y-1">
                {visibleMods.map((mod, idx) => (
                  <button
                    key={mod.path}
                    type="button"
                    disabled={busyPath === mod.path || !mod.capabilities.can_toggle}
                    onClick={() => void handleToggleMod(mod)}
                    className={`flex w-full items-center justify-between rounded-lg border px-3 py-2 text-left text-xs transition-colors ${
                      idx === focusIdx
                        ? 'border-primary/50 bg-primary/10'
                        : 'border-base-content/10 bg-base-200/40 hover:bg-base-200'
                    }`}
                  >
                    <span className="truncate font-medium">{mod.display_name}</span>
                    {mod.is_enabled ? (
                      <CheckCircle2 size={15} className="shrink-0 text-success" />
                    ) : (
                      <Circle size={15} className="shrink-0 text-base-content/35" />
                    )}
                  </button>
                ))}
                {visibleMods.length === 0 && (
                  <p className="py-8 text-center text-xs text-base-content/50">
                    {t('common:labels.no_results', 'No matching mods')}
                  </p>
                )}
              </div>
            )}

            {activeTab === 'mods' && showDetails && focusedMod && (
              <OverlayFocusedDetails
                modName={focusedMod.display_name}
                readme={focusedReadme}
                note={focusedNote}
                onJumpToKeybinds={() => {
                  setShowAllKeybindObjects(false);
                  setConflictsOnlyKeybinds(false);
                  setQuery(focusedMod.display_name);
                  setActiveTab('keybinds');
                }}
              />
            )}
          </main>
        </div>
      )}

      <footer
        data-input-device={inputDevice}
        className="flex h-8 shrink-0 items-center justify-between border-t border-base-content/10 bg-base-200/60 px-3 text-[11px] text-base-content/65"
      >
        <div className="flex items-center gap-3">
          {!pickerMode && (
            <>
              <span className="inline-flex items-center gap-1">
                <InputGlyph chord={isGamepad ? 'LB' : 'PgUp'} style={glyphStyle} />
                <InputGlyph chord={isGamepad ? 'RB' : 'PgDn'} style={glyphStyle} />
                <span>{t('settings:overlay_gamepad.hints.object')}</span>
              </span>
              {activeTab === 'mods' ? (
                <>
                  <span className="inline-flex items-center gap-1">
                    <InputGlyph chord={isGamepad ? 'A' : 'Enter'} style={glyphStyle} />
                    <span>{t('settings:overlay_gamepad.hints.toggle')}</span>
                  </span>
                  <span className="inline-flex items-center gap-1">
                    <InputGlyph chord={isGamepad ? 'Y' : 'Ctrl+Tab'} style={glyphStyle} />
                    <span>
                      {isGamepad
                        ? showDetails
                          ? t('settings:overlay_gamepad.hints.hide_keys', 'Hide info')
                          : t('settings:overlay_gamepad.hints.info', 'Info')
                        : t('settings:overlay_gamepad.tabs.keybinds')}
                    </span>
                  </span>
                  <span className="inline-flex items-center gap-1">
                    <InputGlyph
                      chord={
                        isGamepad ? (bootstrap?.gamepad?.filter_active_combo ?? 'Back+A') : 'Alt+A'
                      }
                      style={glyphStyle}
                    />
                    <span>{t('settings:overlay_gamepad.hints.active')}</span>
                  </span>
                </>
              ) : (
                <span className="inline-flex items-center gap-1">
                  <InputGlyph chord={isGamepad ? 'Y' : 'Ctrl+Tab'} style={glyphStyle} />
                  <span>
                    {isGamepad
                      ? t('settings:overlay_gamepad.keybinds_tab.conflicts_only', {
                          count: totalKeybindConflicts,
                        })
                      : t('settings:overlay_gamepad.tabs.mods')}
                  </span>
                </span>
              )}
            </>
          )}
        </div>
        <span className="inline-flex items-center gap-1">
          <InputGlyph chord={isGamepad ? 'B' : 'Esc'} style={glyphStyle} />
          <span>{t('settings:overlay_gamepad.hints.close')}</span>
        </span>
      </footer>
    </div>
  );
}
