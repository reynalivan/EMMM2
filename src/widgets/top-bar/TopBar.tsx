import {
  useState,
  useRef,
  useEffect,
  useLayoutEffect,
  useCallback,
  useSyncExternalStore,
} from 'react';
import type { ReactNode } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import {
  Activity,
  ArrowLeft,
  ChevronDown,
  Compass,
  Copy,
  Download,
  FolderOpen,
  Globe,
  History,
  Inbox,
  Layers,
  LayoutGrid,
  LoaderCircle,
  Settings,
  ShieldCheck,
} from 'lucide-react';
import { useAppStore } from '@/app/store';
import {
  launchConfiguredGame,
  requiresGameExecutable,
  shouldSkipAutoCloseAfterLaunch,
  useActiveGame,
  useRunningGameIds,
  useVanillaLaunchState,
  type LaunchMode,
} from '@/entities/game';
import { PlaySplitButton } from './PlaySplitButton';
import { useSettingsValue } from '@/entities/settings';
import { commands } from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { toggleRuntimeSafeMode } from '@/shared/lib/safeModeToggle';
import { toast } from '@/shared/ui/toast';
import { HISTORY_ENABLED_VIEWS, HistoryQuickPopover } from '@/features/history';
import {
  notifyFolderConflictMutationError,
  useBackgroundIndexingStatus,
} from '@/features/workspace-runtime';
import GameSelector from './GameSelector';
import GlobalActions from './GlobalActions';
import { SafetyFilterControl } from '@/shared/ui/components/ui/SafetyFilterControl';
import { LiquidSurface } from '@/shared/ui/liquid';
import { useGuardedLaunch } from '@/shared/lib/hooks/useGuardedLaunch';
import { useAppUpdaterStore } from '@/shared/model/appUpdaterStore';
import { useTaskCenterStore } from '@/shared/model/taskCenterStore';
import { TaskCenterPopover } from './TaskCenterPopover';
import {
  APP_MENU_GAP_PX,
  APP_MENU_WIDTH_PX,
  TopBarAppMenu,
  type AppMenuPosition,
} from './TopBarAppMenu';
import { OnboardingIndexingIndicator, RuntimeSyncBadge } from './TopBarStatusIndicators';
import { WindowControls } from '@/shared/ui/window/WindowControls';

const SM_BREAKPOINT_QUERY = '(min-width: 640px)';

function subscribeToSmBreakpoint(onChange: () => void) {
  if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') {
    return () => undefined;
  }
  const media = window.matchMedia(SM_BREAKPOINT_QUERY);
  media.addEventListener('change', onChange);
  return () => media.removeEventListener('change', onChange);
}

function getSmBreakpointSnapshot(): boolean {
  return typeof window !== 'undefined' && typeof window.matchMedia === 'function'
    ? window.matchMedia(SM_BREAKPOINT_QUERY).matches
    : true;
}

export interface TopBarProps {
  launchBar?: ReactNode;
  contextControls?: ReactNode;
}

export default function TopBar({ launchBar, contextControls }: TopBarProps) {
  const { t } = useTranslation(['layout', 'common']);
  const workspaceView = useAppStore((state) => state.workspaceView);
  const previousWorkspaceView = useAppStore((state) => state.previousWorkspaceView);
  const setWorkspaceView = useAppStore((state) => state.setWorkspaceView);
  const setSettingsTab = useAppStore((state) => state.setSettingsTab);
  const openLaunchSetup = useAppStore((state) => state.openLaunchSetup);
  const isAppMenuOpen = useAppStore((state) => state.isAppMenuOpen);
  const setAppMenuOpen = useAppStore((state) => state.setAppMenuOpen);
  const safetyFilter = useAppStore((state) => state.safetyFilter);
  const setSafetyFilter = useAppStore((state) => state.setSafetyFilter);
  const autoCloseLauncher = useAppStore((state) => state.autoCloseLauncher);
  const { activeGame } = useActiveGame();
  const { isGameRunning } = useRunningGameIds(Boolean(activeGame?.id));
  const isActiveGameRunning = isGameRunning(activeGame?.id);
  const {
    vanillaState,
    isRestoring: isRestoringVanilla,
    restoreMods,
  } = useVanillaLaunchState(activeGame?.id);
  const { settings } = useSettingsValue();
  const isSmUp = useSyncExternalStore(subscribeToSmBreakpoint, getSmBreakpointSnapshot);
  const queryClient = useQueryClient();
  const isSafeModeActive = Boolean(
    activeGame?.id && settings?.safety?.runtime_safe_mode_by_game?.[activeGame.id],
  );
  const backgroundIndexingStatus = useBackgroundIndexingStatus();
  const runtimeSync = useAppStore((state) =>
    activeGame?.id ? state.runtimeSyncByGame?.[activeGame.id] : undefined,
  );
  const gameActivation = useAppStore((state) =>
    activeGame?.id ? state.gameActivationByGame?.[activeGame.id] : undefined,
  );
  const availableUpdate = useAppUpdaterStore((state) => state.update);
  const [menuOpen, setMenuOpen] = useState(false);
  const [historyOpen, setHistoryOpen] = useState(false);
  const [taskCenterOpen, setTaskCenterOpen] = useState(false);
  const runningTaskCount = useTaskCenterStore(
    (state) => state.tasks.filter((task) => task.status === 'running').length,
  );
  const hasActiveIndexing = backgroundIndexingStatus.sessions.some((session) =>
    session.games.some((game) => game.phase !== 'Ready'),
  );
  const taskBadgeCount = runningTaskCount + (hasActiveIndexing ? 1 : 0);
  const taskCenterButtonRef = useRef<HTMLButtonElement>(null);
  const { isLaunching, runLaunch } = useGuardedLaunch();
  const [isRetryingRuntime, setIsRetryingRuntime] = useState(false);
  const [isTogglingSafeMode, setIsTogglingSafeMode] = useState(false);
  const topBarHostRef = useRef<HTMLElement | null>(null);
  const menuRef = useRef<HTMLDivElement>(null);
  const menuButtonRef = useRef<HTMLButtonElement>(null);
  const historyButtonRef = useRef<HTMLButtonElement>(null);
  const menuOverlayRef = useRef<HTMLDivElement>(null);
  const wasAppMenuOpen = useRef(isAppMenuOpen);
  const [menuPosition, setMenuPosition] = useState<AppMenuPosition | null>(null);

  useLayoutEffect(() => {
    const element = topBarHostRef.current;
    if (!element) {
      return;
    }

    const syncTopBarHeight = () => {
      const nextHeight = element.offsetHeight;
      if (nextHeight > 0) {
        document.documentElement.style.setProperty('--workspace-topbar-height', `${nextHeight}px`);
      }
    };

    syncTopBarHeight();
    window.addEventListener('resize', syncTopBarHeight);
    if (typeof ResizeObserver === 'undefined') {
      return () => window.removeEventListener('resize', syncTopBarHeight);
    }

    const observer = new ResizeObserver(syncTopBarHeight);
    observer.observe(element);
    return () => {
      observer.disconnect();
      window.removeEventListener('resize', syncTopBarHeight);
    };
  }, [workspaceView]);
  const pageMeta =
    workspaceView === 'dashboard'
      ? { title: t('nav.dashboard'), Icon: LayoutGrid }
      : workspaceView === 'mods'
        ? { title: t('nav.mods_manager'), Icon: FolderOpen }
        : workspaceView === 'mod-inbox'
          ? { title: t('nav.mod_inbox'), Icon: Inbox }
          : workspaceView === 'collections'
            ? { title: t('nav.collections'), Icon: Layers }
            : workspaceView === 'history'
              ? { title: t('nav.history'), Icon: History }
              : workspaceView === 'settings'
                ? { title: t('nav.settings'), Icon: Settings }
                : workspaceView === 'discover'
                  ? { title: t('nav.discover'), Icon: Compass }
                  : workspaceView === 'browser'
                    ? { title: t('nav.web_browser'), Icon: Globe }
                    : workspaceView === 'downloads'
                      ? { title: t('nav.downloads'), Icon: Download }
                      : workspaceView === 'diagnostics'
                        ? { title: t('nav.diagnostics'), Icon: ShieldCheck }
                        : workspaceView === 'mod-conflicts'
                          ? { title: t('nav.mod_conflicts'), Icon: ShieldCheck }
                          : workspaceView === 'folder-conflicts'
                            ? { title: t('nav.folder_conflicts'), Icon: ShieldCheck }
                            : { title: t('nav.storage_optimizer'), Icon: Copy };
  const PageIcon = pageMeta.Icon;
  const pageTitle = pageMeta.title;
  const showLaunchBar = workspaceView === 'dashboard' || workspaceView === 'mods';

  const closeAppMenu = useCallback(() => {
    setMenuOpen(false);
    setMenuPosition(null);
    setAppMenuOpen(false);
  }, [setAppMenuOpen]);

  useEffect(() => {
    if (wasAppMenuOpen.current && !isAppMenuOpen) {
      setMenuOpen(false);
      setMenuPosition(null);
    }
    wasAppMenuOpen.current = isAppMenuOpen;
  }, [isAppMenuOpen]);

  useEffect(() => () => setAppMenuOpen(false), [setAppMenuOpen]);

  useEffect(() => {
    setHistoryOpen(false);
    setTaskCenterOpen(false);
  }, [workspaceView, activeGame?.id]);

  const showHistoryPopoverTrigger = Boolean(
    activeGame?.id && HISTORY_ENABLED_VIEWS.has(workspaceView),
  );

  const executeQuickPlay = (modeOverride?: LaunchMode, vanilla = false) => {
    if (!activeGame) return;
    const skipAutoClose = vanilla || shouldSkipAutoCloseAfterLaunch(activeGame, modeOverride);
    void runLaunch(async () => {
      if (modeOverride || skipAutoClose || vanilla) {
        await launchConfiguredGame(activeGame.id, autoCloseLauncher, modeOverride, {
          skipAutoClose,
          vanilla,
        });
      } else {
        await launchConfiguredGame(activeGame.id, autoCloseLauncher);
      }
      if (vanilla) {
        toast.info(
          t('launch_bar.vanilla_started', {
            defaultValue: 'Vanilla launch started. Use Restore Mods when finished.',
          }),
        );
      } else if (skipAutoClose) {
        toast.info(
          t('launch_bar.loader_started_manual', {
            defaultValue: 'Loader started. Open your game manually.',
          }),
        );
      }
      closeAppMenu();
    });
  };

  const handleQuickPlay = (modeOverride?: LaunchMode) => {
    if (!activeGame || isActiveGameRunning) return;
    if (requiresGameExecutable(activeGame, modeOverride)) {
      const targetMode: LaunchMode = modeOverride ?? activeGame.launch_mode ?? 'standalone';
      if (typeof openLaunchSetup === 'function') {
        openLaunchSetup(activeGame.id, targetMode);
      } else {
        if (targetMode === 'standalone') {
          toast.info(
            t('launch_bar.setup_direct_loader_first', {
              defaultValue: 'Configure Direct Loader (loader .exe) in Settings → Games first.',
            }),
          );
        } else if (targetMode === 'xxmi_managed') {
          toast.info(
            t('launch_bar.setup_xxmi_first', {
              defaultValue: 'Configure XXMI Launcher path in Settings → Games first.',
            }),
          );
        }
        setSettingsTab('games');
        setWorkspaceView('settings');
      }
      closeAppMenu();
      return;
    }
    executeQuickPlay(modeOverride, false);
  };

  const handleQuickPlayVanilla = () => {
    if (!activeGame || isActiveGameRunning || vanillaState) return;
    if (requiresGameExecutable(activeGame)) {
      setSettingsTab('games');
      setWorkspaceView('settings');
      closeAppMenu();
      return;
    }
    executeQuickPlay(undefined, true);
  };

  const handleRestoreVanilla = () => {
    if (!activeGame || isRestoringVanilla) return;
    void restoreMods()
      .then((res) => {
        toast.success(
          t('launch_bar.vanilla_restored', {
            count: res.restored_count,
            defaultValue: `Restored ${res.restored_count} mod(s).`,
          }),
        );
      })
      .catch((error) => toast.error(formatAppError(error)));
  };

  const handleRuntimeRetry = async () => {
    if (!activeGame || isRetryingRuntime || (gameActivation && gameActivation.phase !== 'ready')) {
      return;
    }
    setIsRetryingRuntime(true);
    try {
      await commands.retryRuntimeSync(activeGame.id);
    } catch (cause) {
      toast.error(formatAppError(cause));
    } finally {
      setIsRetryingRuntime(false);
    }
  };

  const handleToggleSafeMode = async () => {
    if (
      !activeGame?.id ||
      isTogglingSafeMode ||
      (gameActivation && gameActivation.phase !== 'ready')
    ) {
      return;
    }
    setIsTogglingSafeMode(true);
    try {
      const enabled = await toggleRuntimeSafeMode(queryClient, activeGame.id);
      toast.success(
        enabled
          ? t('common:safety_filter.safe_mode_on', 'Safe Mode ON')
          : t('common:safety_filter.safe_mode_off', 'Safe Mode OFF'),
      );
    } catch (cause) {
      if (notifyFolderConflictMutationError(cause, activeGame.id)) {
        return;
      }
      toast.error(formatAppError(cause));
    } finally {
      setIsTogglingSafeMode(false);
    }
  };

  const handleMenuToggle = () => {
    if (menuOpen) {
      closeAppMenu();
      return;
    }

    setMenuOpen(true);
    setAppMenuOpen(true);
  };

  useLayoutEffect(() => {
    if (!menuOpen) return;

    const updateMenuPosition = () => {
      const button = menuButtonRef.current;
      if (!button) return;

      const rect = button.getBoundingClientRect();
      const maxLeft = Math.max(
        APP_MENU_GAP_PX,
        window.innerWidth - APP_MENU_WIDTH_PX - APP_MENU_GAP_PX,
      );

      const centeredLeft = rect.left + rect.width / 2 - APP_MENU_WIDTH_PX / 2;
      setMenuPosition({
        left: Math.min(Math.max(centeredLeft, APP_MENU_GAP_PX), maxLeft),
        top: rect.bottom + APP_MENU_GAP_PX,
      });
    };

    updateMenuPosition();
    window.addEventListener('resize', updateMenuPosition);
    return () => window.removeEventListener('resize', updateMenuPosition);
  }, [menuOpen]);

  // Close on click outside
  useEffect(() => {
    if (!menuOpen) return;
    const handler = (e: MouseEvent) => {
      const target = e.target as Node;
      const clickedInsideMenu =
        menuRef.current?.contains(target) || menuOverlayRef.current?.contains(target);

      if (!clickedInsideMenu) {
        closeAppMenu();
      }
    };
    document.addEventListener('mousedown', handler);
    return () => document.removeEventListener('mousedown', handler);
  }, [closeAppMenu, menuOpen]);

  return (
    <header
      ref={topBarHostRef}
      className="absolute inset-x-0 top-0 z-[var(--workspace-layer-topbar)] select-none"
    >
      <LiquidSurface
        liquidRole="nav"
        className="min-h-12 w-full"
        contentClassName="relative flex min-h-12 flex-wrap items-center gap-2 px-3 py-1 md:px-4"
      >
        <div
          data-tauri-drag-region
          data-testid="topbar-drag-region"
          aria-hidden="true"
          className="absolute inset-0 z-0"
        />
        {/* Left Section: Back, Game Switcher, and Mods Manager Safety + Collection pair */}
        <div
          data-testid="topbar-left"
          className="pointer-events-none relative z-10 flex min-w-0 flex-1 items-center justify-start gap-2 sm:gap-2.5 [&>*]:pointer-events-auto"
        >
          {workspaceView !== 'dashboard' && (
            <button
              type="button"
              data-testid="topbar-back-home"
              onClick={() =>
                setWorkspaceView(
                  (workspaceView === 'history' || workspaceView === 'downloads') &&
                    previousWorkspaceView
                    ? previousWorkspaceView
                    : 'dashboard',
                )
              }
              className="btn btn-ghost btn-sm btn-square h-8 min-h-8 w-8 shrink-0 text-base-content/70 hover:bg-base-content/10 hover:text-base-content"
              title={
                (workspaceView === 'history' || workspaceView === 'downloads') &&
                previousWorkspaceView
                  ? t('nav.back', 'Back')
                  : t('nav.dashboard')
              }
              aria-label={
                (workspaceView === 'history' || workspaceView === 'downloads') &&
                previousWorkspaceView
                  ? t('nav.back', 'Back')
                  : t('nav.dashboard')
              }
            >
              <ArrowLeft size={16} aria-hidden="true" />
            </button>
          )}

          {workspaceView === 'settings' ? (
            <div data-tauri-drag-region className="hidden flex-col gap-0.5 sm:flex">
              <span
                data-tauri-drag-region
                className="font-bold text-base leading-none tracking-tight text-base-content"
              >
                {t('app.name')}
              </span>
              <span
                data-tauri-drag-region
                className="hidden text-[11px] text-base-content/50 sm:inline-block"
              >
                {t('app.version')}
              </span>
            </div>
          ) : (
            <>
              <div className="shrink-0">
                {isSmUp ? (
                  <GameSelector
                    playControl={
                      activeGame ? (
                        <PlaySplitButton
                          game={activeGame}
                          isLaunching={isLaunching}
                          isGameRunning={isActiveGameRunning}
                          vanillaState={vanillaState}
                          isRestoringVanilla={isRestoringVanilla}
                          onLaunch={handleQuickPlay}
                          onLaunchVanilla={handleQuickPlayVanilla}
                          onRestoreVanilla={handleRestoreVanilla}
                          onOpenLaunchSettings={() => {
                            setSettingsTab('games');
                            setWorkspaceView('settings');
                            closeAppMenu();
                          }}
                        />
                      ) : undefined
                    }
                  />
                ) : (
                  <GameSelector compact />
                )}
              </div>
              {workspaceView === 'mods' && (
                <div className="hidden min-w-0 items-center gap-0.5 rounded-lg border border-base-content/10 bg-base-200/40 p-0.5 xl:flex">
                  {activeGame?.id && isSafeModeActive && (
                    <button
                      type="button"
                      className="btn btn-warning btn-xs h-7 min-h-7 gap-1 px-2 text-warning-content"
                      onClick={() => void handleToggleSafeMode()}
                      disabled={
                        isTogglingSafeMode ||
                        (gameActivation !== undefined && gameActivation.phase !== 'ready')
                      }
                      title={t('common:safety_filter.safe_mode_toggle_title')}
                      aria-pressed={isSafeModeActive}
                    >
                      {isTogglingSafeMode ? (
                        <LoaderCircle size={13} className="animate-spin" aria-hidden="true" />
                      ) : (
                        <ShieldCheck size={13} aria-hidden="true" />
                      )}
                      <span className="text-[11px] font-medium">
                        {t('common:safety_filter.safe_mode_on', 'Safe Mode ON')}
                      </span>
                    </button>
                  )}
                  <SafetyFilterControl
                    value={safetyFilter}
                    onChange={setSafetyFilter}
                    compact
                    align="start"
                  />
                  {contextControls && (
                    <>
                      <span className="h-4 w-px bg-base-content/12" aria-hidden="true" />
                      <div className="min-w-0">{contextControls}</div>
                    </>
                  )}
                </div>
              )}
              <OnboardingIndexingIndicator sessions={backgroundIndexingStatus.sessions} />
              {runtimeSync &&
                (runtimeSync.phase === 'queued' ||
                  runtimeSync.phase === 'running' ||
                  runtimeSync.phase === 'failed') && (
                  <RuntimeSyncBadge
                    phase={runtimeSync.phase}
                    message={runtimeSync.message}
                    canRetry={!gameActivation || gameActivation.phase === 'ready'}
                    isRetrying={isRetryingRuntime}
                    onRetry={() => void handleRuntimeRetry()}
                  />
                )}
            </>
          )}
        </div>

        {/* Center Section: Merged Navigation Dropdown (Icon + Page Title + Chevron) */}
        <div
          ref={menuRef}
          data-testid="topbar-center"
          className="pointer-events-none relative z-20 flex shrink-0 items-center justify-center md:absolute md:left-1/2 md:-translate-x-1/2 [&>*]:pointer-events-auto"
        >
          <button
            ref={menuButtonRef}
            type="button"
            onClick={handleMenuToggle}
            aria-expanded={menuOpen}
            title={t('nav.app_menu_tip')}
            className={`inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border px-2.5 text-xs font-medium transition-[background-color,border-color,color] duration-150 sm:text-sm ${
              menuOpen
                ? 'border-primary/35 bg-primary/10 text-primary'
                : 'border-base-content/12 bg-base-200/50 text-base-content/85 hover:border-base-content/20 hover:bg-base-200 hover:text-base-content'
            }`}
          >
            <PageIcon size={16} className="shrink-0 opacity-80" aria-hidden="true" />
            <span className="max-w-36 truncate sm:max-w-52">{pageTitle}</span>
            <ChevronDown
              size={14}
              className={`shrink-0 opacity-60 transition-transform duration-150 ${
                menuOpen ? 'rotate-180' : ''
              }`}
              aria-hidden="true"
            />
          </button>
        </div>

        {/* Right Section: Page Actions Portal + Global Actions + History + Window Controls */}
        <div
          data-testid="topbar-right"
          className="pointer-events-none relative z-10 flex min-w-0 flex-1 items-center justify-end gap-1 sm:gap-2"
        >
          <div
            id="topbar-actions-portal"
            className="pointer-events-none flex min-w-0 items-center gap-1 empty:hidden sm:gap-2 [&>*]:pointer-events-auto"
          />
          {workspaceView !== 'mod-inbox' && (
            <div className="pointer-events-auto flex items-center gap-1 sm:gap-2">
              <GlobalActions
                launchBar={showLaunchBar ? launchBar : undefined}
                safetyFilter={workspaceView === 'mods' ? safetyFilter : undefined}
                onSafetyFilterChange={workspaceView === 'mods' ? setSafetyFilter : undefined}
              />
            </div>
          )}
          <button
            ref={taskCenterButtonRef}
            type="button"
            data-testid="topbar-task-center-btn"
            className={`pointer-events-auto btn btn-ghost btn-sm btn-square relative h-8 min-h-8 w-8 ${
              taskCenterOpen
                ? 'bg-primary/15 text-primary'
                : 'text-base-content/75 hover:bg-base-content/10'
            }`}
            title={t('nav.task_center', 'Tasks & Downloads')}
            aria-label={t('nav.task_center', 'Tasks & Downloads')}
            aria-expanded={taskCenterOpen}
            onClick={() => {
              if (menuOpen) closeAppMenu();
              setHistoryOpen(false);
              setTaskCenterOpen((prev) => !prev);
            }}
          >
            {taskBadgeCount > 0 ? (
              <LoaderCircle size={16} className="animate-spin text-primary" aria-hidden="true" />
            ) : (
              <Activity size={16} aria-hidden="true" />
            )}
            {(taskBadgeCount > 0 || availableUpdate) && (
              <span
                className={`absolute right-1 top-1 h-1.5 w-1.5 rounded-full ${
                  taskBadgeCount > 0 ? 'bg-primary' : 'bg-info'
                }`}
                aria-hidden="true"
              />
            )}
          </button>
          {showHistoryPopoverTrigger && (
            <button
              ref={historyButtonRef}
              type="button"
              data-testid="topbar-history-btn"
              className={`pointer-events-auto btn btn-ghost btn-sm btn-square h-8 min-h-8 w-8 ${
                historyOpen
                  ? 'bg-primary/15 text-primary'
                  : 'text-base-content/75 hover:bg-base-content/10'
              }`}
              title={`${t('nav.history')} (Ctrl+Z / Ctrl+Y)`}
              aria-label={t('nav.history')}
              aria-expanded={historyOpen}
              onClick={() => {
                if (menuOpen) closeAppMenu();
                setTaskCenterOpen(false);
                setHistoryOpen((prev) => !prev);
              }}
            >
              <History size={16} aria-hidden="true" />
            </button>
          )}
          <div className="pointer-events-auto flex items-center">
            <WindowControls />
          </div>
        </div>
        <TaskCenterPopover
          open={taskCenterOpen}
          gameId={activeGame?.id ?? null}
          anchorRef={taskCenterButtonRef}
          onClose={() => setTaskCenterOpen(false)}
          onOpenDownloads={() => setWorkspaceView('downloads')}
          onOpenUpdates={() => {
            setSettingsTab('general');
            setWorkspaceView('settings');
          }}
        />
        <HistoryQuickPopover
          open={historyOpen && showHistoryPopoverTrigger}
          gameId={activeGame?.id ?? null}
          anchorRef={historyButtonRef}
          onClose={() => setHistoryOpen(false)}
          onOpenFullHistory={() => setWorkspaceView('history')}
        />
        <TopBarAppMenu
          open={menuOpen}
          position={menuPosition}
          menuOverlayRef={menuOverlayRef}
          workspaceView={workspaceView}
          availableUpdateVersion={availableUpdate?.version}
          onSelectView={setWorkspaceView}
          onClose={closeAppMenu}
        />
      </LiquidSurface>
    </header>
  );
}
