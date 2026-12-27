import {
  useEffect,
  useRef,
  useState,
  type Dispatch,
  type MutableRefObject,
  type SetStateAction,
} from 'react';
import { listen } from '@tauri-apps/api/event';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { commands, type WorkspaceExplorerNode } from '@/shared/api/tauri/bindings';

export type OverlayInputDevice = 'keyboard' | 'gamepad';

export type GamepadActionEvent =
  | { kind: 'toggle_overlay' }
  | { kind: 'filter_active_only' }
  | {
      kind: 'button';
      button:
        | 'dpad_up'
        | 'dpad_down'
        | 'dpad_left'
        | 'dpad_right'
        | 'start'
        | 'back'
        | 'left_shoulder'
        | 'right_shoulder'
        | 'a'
        | 'b'
        | 'x'
        | 'y';
    };

export function useOverlayWindowBoundsPersistence() {
  // Persist overlay window size & position (debounced) so reopening restores last bounds.
  useEffect(() => {
    const win = getCurrentWindow();
    let disposed = false;
    let timer: number | undefined;
    const scheduleSave = () => {
      if (timer !== undefined) window.clearTimeout(timer);
      timer = window.setTimeout(() => {
        void Promise.all([win.outerSize(), win.outerPosition()])
          .then(([size, pos]) => commands.saveOverlayBounds(size.width, size.height, pos.x, pos.y))
          .catch(() => {
            // Ignore transient bounds persistence errors during rapid resize/close.
          });
      }, 500);
    };
    let unlistenResize: (() => void) | undefined;
    let unlistenMove: (() => void) | undefined;
    void win
      .onResized(scheduleSave)
      .then((fn) => {
        if (disposed) fn();
        else unlistenResize = fn;
      })
      .catch((error: unknown) => {
        console.error('Failed to register overlay resize listener', error);
      });
    void win
      .onMoved(scheduleSave)
      .then((fn) => {
        if (disposed) fn();
        else unlistenMove = fn;
      })
      .catch((error: unknown) => {
        console.error('Failed to register overlay move listener', error);
      });
    return () => {
      disposed = true;
      if (timer !== undefined) window.clearTimeout(timer);
      unlistenResize?.();
      unlistenMove?.();
    };
  }, []);
}

interface OverlayShownPayload {
  picker_mode?: boolean;
}

interface UseOverlayInputEventsParams {
  activeTab: 'mods' | 'keybinds';
  layoutMode: 'compact_grid' | 'carousel';
  isPinned: boolean;
  pickerMode: boolean;
  visibleMods: WorkspaceExplorerNode[];
  focusIdx: number;
  activeGameId: string | null;
  selectedObjectPathRef: MutableRefObject<string | null>;
  handleToggleMod: (mod: WorkspaceExplorerNode) => Promise<void>;
  cycleObject: (delta: number) => void;
  refreshBootstrap: () => Promise<void>;
  loadWorkspace: (gameId: string, objectPath: string | null) => Promise<void>;
  loadOverlayKeybinds: (gameId: string) => Promise<void>;
  onOverlayHidden: () => void;
  setPickerMode: Dispatch<SetStateAction<boolean>>;
  setActiveTab: Dispatch<SetStateAction<'mods' | 'keybinds'>>;
  setActiveOnly: Dispatch<SetStateAction<boolean>>;
  setConflictsOnlyKeybinds: Dispatch<SetStateAction<boolean>>;
  setShowAllKeybindObjects: Dispatch<SetStateAction<boolean>>;
  setShowDetails: Dispatch<SetStateAction<boolean>>;
  setFocusIdx: Dispatch<SetStateAction<number>>;
}

export function useOverlayInputEvents({
  activeTab,
  layoutMode,
  isPinned,
  pickerMode,
  visibleMods,
  focusIdx,
  activeGameId,
  selectedObjectPathRef,
  handleToggleMod,
  cycleObject,
  refreshBootstrap,
  loadWorkspace,
  loadOverlayKeybinds,
  onOverlayHidden,
  setPickerMode,
  setActiveTab,
  setActiveOnly,
  setConflictsOnlyKeybinds,
  setShowAllKeybindObjects,
  setShowDetails,
  setFocusIdx,
}: UseOverlayInputEventsParams): { inputDevice: OverlayInputDevice } {
  const [inputDevice, setInputDevice] = useState<OverlayInputDevice>('keyboard');

  const visibleModsRef = useRef(visibleMods);
  const focusIdxRef = useRef(focusIdx);
  const handleToggleModRef = useRef(handleToggleMod);
  const cycleObjectRef = useRef(cycleObject);
  const refreshBootstrapRef = useRef(refreshBootstrap);
  const loadWorkspaceRef = useRef(loadWorkspace);
  const loadOverlayKeybindsRef = useRef(loadOverlayKeybinds);
  const onOverlayHiddenRef = useRef(onOverlayHidden);
  const activeTabRef = useRef(activeTab);
  const activeGameIdRef = useRef<string | null>(activeGameId);
  const isPinnedRef = useRef(isPinned);
  const layoutModeRef = useRef(layoutMode);
  const pickerModeRef = useRef(pickerMode);
  const lastShownAtRef = useRef<number>(0);

  useEffect(() => {
    visibleModsRef.current = visibleMods;
    focusIdxRef.current = focusIdx;
    handleToggleModRef.current = handleToggleMod;
    cycleObjectRef.current = cycleObject;
    refreshBootstrapRef.current = refreshBootstrap;
    loadWorkspaceRef.current = loadWorkspace;
    loadOverlayKeybindsRef.current = loadOverlayKeybinds;
    onOverlayHiddenRef.current = onOverlayHidden;
    activeTabRef.current = activeTab;
    activeGameIdRef.current = activeGameId;
    isPinnedRef.current = isPinned;
    layoutModeRef.current = layoutMode;
    pickerModeRef.current = pickerMode;
  }, [
    visibleMods,
    focusIdx,
    handleToggleMod,
    cycleObject,
    refreshBootstrap,
    loadWorkspace,
    loadOverlayKeybinds,
    onOverlayHidden,
    activeTab,
    activeGameId,
    isPinned,
    layoutMode,
    pickerMode,
  ]);

  useEffect(() => {
    const onPointerOrWheel = () => setInputDevice('keyboard');
    window.addEventListener('pointerdown', onPointerOrWheel, { passive: true });
    window.addEventListener('wheel', onPointerOrWheel, { passive: true });
    return () => {
      window.removeEventListener('pointerdown', onPointerOrWheel);
      window.removeEventListener('wheel', onPointerOrWheel);
    };
  }, []);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      setInputDevice('keyboard');
      if (e.target instanceof HTMLInputElement) return;
      if (e.key === 'Escape') {
        void commands.hideIngameOverlay();
      } else if (pickerMode) {
        return;
      } else if (e.key === 'PageUp') {
        e.preventDefault();
        setShowAllKeybindObjects(false);
        cycleObjectRef.current(-1);
      } else if (e.key === 'PageDown') {
        e.preventDefault();
        setShowAllKeybindObjects(false);
        cycleObjectRef.current(1);
      } else if (e.ctrlKey && e.key === 'Tab') {
        e.preventDefault();
        setActiveTab((prev) => (prev === 'mods' ? 'keybinds' : 'mods'));
      } else if (activeTab === 'mods' && e.altKey && e.key.toLowerCase() === 'a') {
        e.preventDefault();
        setActiveOnly((v) => !v);
      } else if (
        activeTab === 'mods' &&
        (e.key === 'ArrowDown' || (layoutMode === 'carousel' && e.key === 'ArrowRight'))
      ) {
        e.preventDefault();
        setFocusIdx((i) => Math.min(i + 1, Math.max(visibleMods.length - 1, 0)));
      } else if (
        activeTab === 'mods' &&
        (e.key === 'ArrowUp' || (layoutMode === 'carousel' && e.key === 'ArrowLeft'))
      ) {
        e.preventDefault();
        setFocusIdx((i) => Math.max(i - 1, 0));
      } else if (activeTab === 'mods' && (e.key === 'Enter' || e.key === ' ')) {
        const mod = visibleMods[focusIdx];
        if (mod) {
          e.preventDefault();
          void handleToggleMod(mod);
        }
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [
    activeTab,
    layoutMode,
    pickerMode,
    visibleMods,
    focusIdx,
    handleToggleMod,
    setActiveTab,
    setActiveOnly,
    setFocusIdx,
    setShowAllKeybindObjects,
  ]);

  useEffect(() => {
    let disposed = false;
    let unlistenGamepad: (() => void) | undefined;
    let unlistenShown: (() => void) | undefined;
    let unlistenHidden: (() => void) | undefined;
    let unlistenConfigChanged: (() => void) | undefined;
    let unlistenSwitchGame: (() => void) | undefined;
    let unlistenFocus: (() => void) | undefined;

    void listen<GamepadActionEvent>('overlay:gamepad-input', (event) => {
      setInputDevice('gamepad');
      if (pickerModeRef.current) return;
      const payload = event.payload;
      if (payload.kind === 'filter_active_only') {
        if (activeTabRef.current === 'keybinds') {
          setConflictsOnlyKeybinds((v) => !v);
        } else {
          setActiveOnly((v) => !v);
        }
      } else if (payload.kind === 'button') {
        switch (payload.button) {
          case 'dpad_down':
            if (activeTabRef.current === 'mods') {
              setFocusIdx((i) => Math.min(i + 1, Math.max(visibleModsRef.current.length - 1, 0)));
            }
            break;
          case 'dpad_up':
            if (activeTabRef.current === 'mods') {
              setFocusIdx((i) => Math.max(i - 1, 0));
            }
            break;
          case 'dpad_right':
            if (activeTabRef.current === 'mods' && layoutModeRef.current === 'carousel') {
              setFocusIdx((i) => Math.min(i + 1, Math.max(visibleModsRef.current.length - 1, 0)));
            }
            break;
          case 'dpad_left':
            if (activeTabRef.current === 'mods' && layoutModeRef.current === 'carousel') {
              setFocusIdx((i) => Math.max(i - 1, 0));
            }
            break;
          case 'left_shoulder':
            setShowAllKeybindObjects(false);
            cycleObjectRef.current(-1);
            break;
          case 'right_shoulder':
            setShowAllKeybindObjects(false);
            cycleObjectRef.current(1);
            break;
          case 'a': {
            if (activeTabRef.current === 'mods') {
              const mod = visibleModsRef.current[focusIdxRef.current];
              if (mod) void handleToggleModRef.current(mod);
            }
            break;
          }
          case 'b':
            void commands.hideIngameOverlay();
            break;
          case 'y':
            if (activeTabRef.current === 'keybinds') {
              setConflictsOnlyKeybinds((prev) => !prev);
            } else {
              setShowDetails((prev) => !prev);
            }
            break;
          default:
            break;
        }
      }
    })
      .then((fn) => {
        if (disposed) fn();
        else unlistenGamepad = fn;
      })
      .catch((error: unknown) => {
        console.error('Failed to register overlay gamepad listener', error);
      });

    void listen<OverlayShownPayload>('overlay:shown', (event) => {
      lastShownAtRef.current = Date.now();
      if (typeof event.payload?.picker_mode === 'boolean') {
        setPickerMode(event.payload.picker_mode);
      }
      void refreshBootstrapRef.current();
      const currentGameId = activeGameIdRef.current;
      if (currentGameId) {
        void loadWorkspaceRef.current(currentGameId, selectedObjectPathRef.current);
        if (activeTabRef.current === 'keybinds') {
          void loadOverlayKeybindsRef.current(currentGameId);
        }
      }
    })
      .then((fn) => {
        if (disposed) fn();
        else unlistenShown = fn;
      })
      .catch((error: unknown) => {
        console.error('Failed to register overlay shown listener', error);
      });

    void listen('overlay:hidden', () => {
      onOverlayHiddenRef.current();
    })
      .then((fn) => {
        if (disposed) fn();
        else unlistenHidden = fn;
      })
      .catch((error: unknown) => {
        console.error('Failed to register overlay hidden listener', error);
      });

    const currentWindow = getCurrentWindow();
    if (typeof currentWindow.onFocusChanged === 'function') {
      void currentWindow
        .onFocusChanged(({ payload: focused }) => {
          if (!focused && !isPinnedRef.current && Date.now() - lastShownAtRef.current > 250) {
            void commands.hideIngameOverlay();
          }
        })
        .then((fn) => {
          if (disposed) fn();
          else unlistenFocus = fn;
        })
        .catch(() => {
          // Ignore focus listener errors in test/browser harnesses.
        });
    }

    void listen('overlay:config-changed', () => {
      void refreshBootstrapRef.current();
    })
      .then((fn) => {
        if (disposed) fn();
        else unlistenConfigChanged = fn;
      })
      .catch((error: unknown) => {
        console.error('Failed to register overlay config-changed listener', error);
      });

    void listen('cli:switch-game', () => {
      void refreshBootstrapRef.current();
    })
      .then((fn) => {
        if (disposed) fn();
        else unlistenSwitchGame = fn;
      })
      .catch((error: unknown) => {
        console.error('Failed to register cli switch-game listener', error);
      });

    return () => {
      disposed = true;
      unlistenGamepad?.();
      unlistenShown?.();
      unlistenHidden?.();
      unlistenConfigChanged?.();
      unlistenSwitchGame?.();
      unlistenFocus?.();
    };
  }, [
    selectedObjectPathRef,
    setActiveOnly,
    setConflictsOnlyKeybinds,
    setFocusIdx,
    setPickerMode,
    setShowAllKeybindObjects,
    setShowDetails,
  ]);

  return { inputDevice };
}
