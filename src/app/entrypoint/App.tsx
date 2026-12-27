import { lazy, Suspense, type ReactNode, useCallback, useEffect, useRef, useState } from 'react';
import { subscribeTauriEvent } from '@/shared/lib/hooks/useTauriEvent';
import { useLocation, useNavigate, Routes, Route, Navigate } from 'react-router-dom';
import { useQueryClient } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import { initLogger } from '@/shared/lib/logger';
import { useAppStore } from '@/app/store';
import { useActiveGame } from '@/entities/game';
import { LiquidThemeProvider, useSettingsValue } from '@/entities/settings';
import i18n, { changeAppLanguage } from '@/shared/i18n/config';
import { useThemeRuntime } from '@/pages/settings';
import type { AppSettings } from '@/shared/api/tauri/bindings.gen';
import type { PipelineTask } from '@/entities/task';
import { CollectionContextControls } from '@/pages/collections';
import { commands } from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { publishQueryScopes } from '@/shared/lib/queryRefresh';
import { setFrontendTelemetryEnabled } from '@/shared/lib/telemetry';
import { dismissSplash } from '@/shared/lib/dismissSplash';
import { isDemoMode } from '@/shared/lib/appMode';
import { toast } from '@/shared/ui/toast';
import { useDeepLinkListener } from '@/app/hooks/useDeepLinkListener';
import { useGlobalUrlPaste } from '@/shared/lib/hooks/useGlobalUrlPaste';
import { useIdleReady } from '@/shared/lib/hooks/useIdleReady';
import { useQuickUndoShortcut } from '@/features/history';
import { AppShell } from '@/widgets/app-shell';
import { useAppUpdaterStore } from '@/shared/model/appUpdaterStore';
import { GameIndexingOverlay, TopBar } from '@/widgets/top-bar';
import { ExternalChangeHandler } from '@/features/file-watcher';
import { LaunchBar } from '@/widgets/launch-bar';
import { WindowDragBar } from '@/shared/ui/window/WindowDragBar';
import { AppGlobalOverlays } from './AppGlobalOverlays';
import { StartupRecoveryView } from './StartupRecoveryView';
import { WorkspaceContentFallback, type WorkspaceFallbackView } from './WorkspaceContentFallback';
import { useCliGameSwitchListener } from './useCliGameSwitchListener';
import { waitForGameActivationReady } from './waitForGameActivationReady';
import { useBackgroundIndexingStatus, useGameSwitch } from '@/features/workspace-runtime';

import type { ConfigStatus } from '@/shared/api/tauri/bindings';

const RecoveryDialog = lazy(() =>
  import('@/pages/collections/components/RecoveryDialog').then((m) => ({
    default: m.RecoveryDialog,
  })),
);
const ImportBatchWizardHost = lazy(() =>
  import('@/features/import-batches').then((m) => ({ default: m.ImportBatchWizardHost })),
);
const ObjectClassificationWizardHost = lazy(() =>
  import('@/features/match-wizard').then((m) => ({ default: m.ObjectClassificationWizardHost })),
);

const loadDashboard = () => import('@/pages/dashboard/Dashboard');
const Dashboard = lazy(loadDashboard);
const CollectionsPage = lazy(() => import('@/pages/collections/CollectionsPage'));
const HistoryPage = lazy(() => import('@/pages/history/HistoryPage'));
const SettingsPage = lazy(() => import('@/pages/settings/SettingsPage'));
const ModInboxPage = lazy(() => import('@/pages/mod-inbox/ModInboxPage'));
const ConflictReportPage = lazy(() => import('@/pages/conflicts/ConflictReportPage'));
const StorageOptimizerPage = lazy(() => import('@/features/scanner/StorageOptimizerPage'));
const DiagnosticsPage = lazy(() => import('@/pages/diagnostics/DiagnosticsPage'));
const DiscoverPage = lazy(() => import('@/pages/discover/DiscoverPage'));
const BrowserPage = lazy(() =>
  import('@/pages/browser/components/BrowserPage').then(({ BrowserPage: Component }) => ({
    default: Component,
  })),
);
const DownloadsPage = lazy(() => import('@/pages/browser/components/DownloadsPage'));
const ObjectList = lazy(() => import('@/widgets/object-sidebar/ObjectList'));
const FolderGrid = lazy(() => import('@/widgets/mod-explorer/FolderGrid'));
const PreviewPanel = lazy(() => import('@/widgets/mod-preview/PreviewPanel'));
const ExplorerEmptyState = lazy(
  () => import('@/widgets/mod-explorer/components/ExplorerEmptyState'),
);
const WelcomeScreen = lazy(() =>
  import('@/pages/onboarding').then(({ WelcomeScreen: Component }) => ({
    default: Component,
  })),
);

function deferWorkspaceContent(content: ReactNode, view?: WorkspaceFallbackView) {
  return <Suspense fallback={<WorkspaceContentFallback view={view} />}>{content}</Suspense>;
}

function isBackendStartupError(error: unknown): boolean {
  const hasTauriBridge = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
  const isStructuredAppError = typeof error === 'object' && error !== null && 'type' in error;
  return hasTauriBridge || isStructuredAppError;
}

function AppRouter() {
  const { t } = useTranslation(['layout']);
  const navigate = useNavigate();
  const location = useLocation();
  const startupPath = useRef(location.pathname);
  const startupStarted = useRef(false);
  const queryClient = useQueryClient();
  const [pendingTasks, setPendingTasks] = useState<PipelineTask[]>([]);
  const [isRecoveryDialogOpen, setIsRecoveryDialogOpen] = useState(false);
  const [isBootChecking, setIsBootChecking] = useState(true);
  const [fallbackRoute, setFallbackRoute] = useState<'/dashboard' | '/welcome'>('/dashboard');
  const [startupError, setStartupError] = useState<string | null>(null);
  const [isResettingStartupDb, setIsResettingStartupDb] = useState(false);

  const applyConfigStatusPromise = useCallback(
    (
      configPromise: Promise<ConfigStatus>,
      { dismissSplashScreen = true }: { dismissSplashScreen?: boolean } = {},
    ): Promise<void> => {
      return configPromise
        .then((configStatus) => {
          setStartupError(null);
          if (configStatus !== 'HasConfig') {
            setFallbackRoute('/welcome');
            navigate('/welcome', { replace: true });
            if (dismissSplashScreen) dismissSplash();
            return;
          }
          setFallbackRoute('/dashboard');
          // Start store hydration synchronously before navigating so Dashboard holds its
          // skeleton instead of firing a redundant `getDashboardStats(null)` request.
          void loadDashboard();
          void useAppStore
            .getState()
            .initStore()
            .catch((e) => {
              console.error('Failed to init store:', e);
              setStartupError(formatAppError(e));
            });
          navigate('/dashboard', { replace: true });
          if (dismissSplashScreen) {
            if (typeof performance !== 'undefined') {
              performance.mark('emmm:shell_ready');
            }
            dismissSplash();
          }
        })
        .catch((error: unknown) => {
          if (isBackendStartupError(error)) {
            console.error('Failed startup config check:', error);
            setStartupError(formatAppError(error));
            if (dismissSplashScreen) dismissSplash();
            return;
          }
          // Fallback for frontend-only browser dev mode without Tauri IPC
          console.warn('Backend not detected, defaulting to Welcome');
          navigate('/welcome', { replace: true });
          if (dismissSplashScreen) dismissSplash();
        });
    },
    [navigate],
  );

  const checkConfigStatus = useCallback(
    (options: { dismissSplashScreen?: boolean } = {}): Promise<void> =>
      applyConfigStatusPromise(commands.checkConfigStatus(), options),
    [applyConfigStatusPromise],
  );

  const handleRequireOnboarding = useCallback(() => {
    setFallbackRoute('/welcome');
    navigate('/welcome', { replace: true });
  }, [navigate]);

  useEffect(() => {
    if (startupStarted.current) return;
    startupStarted.current = true;
    if (isDemoMode) {
      if (startupPath.current !== '/welcome') {
        navigate('/dashboard', { replace: true });
      }
      dismissSplash();
      setIsBootChecking(false);
      return;
    }

    initLogger().catch(console.error);
    // Warm the Dashboard chunk immediately while the fast config check resolves.
    void loadDashboard();

    // Passive startup must not rename anything on disk.
    // Only recovery resume or apply_collection may perform physical renames.
    // Disk Reconcile at boot is read/projection-only.
    // Run recovery check independently as a non-blocking overlay so it never stalls initial shell mount.
    void commands
      .appStartupCheck()
      .then((tasks: PipelineTask[]) => {
        if (tasks && tasks.length > 0) {
          setPendingTasks(tasks);
          setIsRecoveryDialogOpen(true);
        }
      })
      .catch((e: unknown) => {
        console.error('Failed recovery check:', e);
      });

    void applyConfigStatusPromise(commands.checkConfigStatus()).finally(() => {
      setIsBootChecking(false);
    });
  }, [applyConfigStatusPromise, navigate]);

  useEffect(() => {
    if (isDemoMode) return;
    const stopRecovery = subscribeTauriEvent('recovery:required', () => {
      void commands
        .appStartupCheck()
        .then((tasks) => {
          if (tasks.length > 0) {
            setPendingTasks(tasks);
            setIsRecoveryDialogOpen(true);
          }
        })
        .catch((error: unknown) => {
          console.warn('Could not fetch recovery tasks after recovery:required event:', error);
        });
    });
    const stopToolExit = subscribeTauriEvent<{
      tool_name: string;
      exit_code: number | null;
      success: boolean;
      error: string | null;
    }>('external-tool:exited', ({ payload }) => {
      if (!payload) return;
      if (payload.success) {
        toast.success(`${payload.tool_name} finished (exit ${payload.exit_code ?? 0})`);
      } else {
        toast.warning(
          payload.error
            ? `${payload.tool_name} failed: ${payload.error}`
            : `${payload.tool_name} exited with code ${payload.exit_code ?? 'unknown'}`,
        );
      }
    });
    return () => {
      stopRecovery();
      stopToolExit();
    };
  }, []);

  if (isBootChecking) {
    return (
      <div
        className="h-screen w-screen bg-base-100"
        role="status"
        aria-busy="true"
        aria-label={t('layout:fallback.loading_workspace', 'Loading workspace')}
      >
        <WindowDragBar />
      </div>
    );
  }

  if (startupError) {
    return (
      <StartupRecoveryView
        startupError={startupError}
        isResettingStartupDb={isResettingStartupDb}
        onResetDb={() => {
          setIsResettingStartupDb(true);
          void commands
            .resetDatabase()
            .then(() => checkConfigStatus({ dismissSplashScreen: false }))
            .catch((error: unknown) => {
              setStartupError(formatAppError(error));
            })
            .finally(() => {
              setIsResettingStartupDb(false);
            });
        }}
        onRetry={() => void checkConfigStatus({ dismissSplashScreen: false })}
      />
    );
  }

  return (
    <>
      <Routes>
        <Route
          path="/welcome"
          element={
            <Suspense fallback={null}>
              <WelcomeScreen
                onComplete={async (games, startBackgroundIndexing) => {
                  if (games && games.length > 0) {
                    // The first game was reconciled on the onboarding screen.
                    // Activation must accept that disk proof before the dashboard
                    // exposes its switches; unrelated queries can hydrate later.
                    queryClient.setQueryData<AppSettings | undefined>(['settings'], (current) =>
                      current ? { ...current, games, active_game_id: games[0].id } : current,
                    );
                    await useAppStore.getState().setActiveGameId(games[0].id, {
                      deferWorkspacePrefetch: true,
                      requireActivationStatusListener: true,
                    });
                    await waitForGameActivationReady(games[0].id);
                  }
                  await startBackgroundIndexing();
                  if (games && games.length > 0) {
                    await publishQueryScopes(queryClient, ['settings'], 'all');
                  }
                  useAppStore.getState().setWorkspaceView('dashboard');
                  setFallbackRoute('/dashboard');
                  navigate('/dashboard', { replace: true });

                  // These are cache warmers, not navigation prerequisites. Calling
                  // initStore after the active ID is published also avoids a second
                  // set_active_game command for the newly indexed first game.
                  void Promise.all([
                    publishQueryScopes(queryClient, ['dashboard']),
                    useAppStore.getState().initStore(),
                  ]).catch((error: unknown) => {
                    console.error('Failed to finish onboarding dashboard hydration', error);
                  });
                }}
              />
            </Suspense>
          }
        />
        <Route
          path="/dashboard"
          element={<DashboardWorkspace onRequireOnboarding={handleRequireOnboarding} />}
        />
        <Route path="*" element={<Navigate to={fallbackRoute} replace />} />
      </Routes>
      {pendingTasks.length > 0 && isRecoveryDialogOpen && (
        <Suspense fallback={null}>
          <RecoveryDialog
            tasks={pendingTasks}
            onClose={() => setIsRecoveryDialogOpen(false)}
            onResolved={(remainingTasks) => {
              setPendingTasks(remainingTasks);
              if (remainingTasks.length === 0) {
                setIsRecoveryDialogOpen(false);
              }
            }}
          />
        </Suspense>
      )}
    </>
  );
}

export function DashboardWorkspace({
  onRequireOnboarding,
}: {
  onRequireOnboarding?: () => void;
} = {}) {
  const { t } = useTranslation(['layout']);
  const workspaceView = useAppStore((state) => state.workspaceView);
  const selectedObjectFolderPath = useAppStore((state) => state.selectedObjectFolderPath);
  const activeGameId = useAppStore((state) => state.activeGameId);
  const requestedGameId = useAppStore((state) => state.requestedGameId);
  const startupRecoveryGameId = useAppStore((state) => state.startupRecoveryGameId);
  const {
    activeGame,
    games,
    isLoading: gamesLoading,
    error: gamesError,
    hasLoadedSettings,
  } = useActiveGame();
  const idleWizardsReady = useIdleReady(1200);

  useEffect(() => {
    if (!isDemoMode && hasLoadedSettings && !gamesLoading && !gamesError && games.length === 0) {
      onRequireOnboarding?.();
    }
  }, [games.length, gamesError, gamesLoading, hasLoadedSettings, onRequireOnboarding]);
  const backgroundIndexingStatus = useBackgroundIndexingStatus();
  const { switchGame } = useGameSwitch();
  const selectedGameId = requestedGameId ?? activeGameId;
  const selectedGame = games.find((game) => game.id === selectedGameId);
  const activation = useAppStore((state) =>
    selectedGameId ? state.gameActivationByGame[selectedGameId] : undefined,
  );
  const progress = useAppStore((state) =>
    selectedGameId && requestedGameId === null
      ? (state.diskReconcileByGame[selectedGameId]?.progress ?? null)
      : null,
  );
  const provisionalStartup =
    requestedGameId !== null && activeGameId === null && startupRecoveryGameId === requestedGameId;
  const phase =
    requestedGameId !== null && (!provisionalStartup || activation?.phase === 'ready')
      ? 'syncing'
      : (activation?.phase ?? 'syncing');
  const gameWorkspaceView =
    workspaceView !== 'settings' && workspaceView !== 'browser' && workspaceView !== 'downloads';
  const canReadDashboard =
    workspaceView === 'dashboard' &&
    phase === 'syncing' &&
    startupRecoveryGameId === selectedGameId &&
    (requestedGameId === null || provisionalStartup);
  const canBrowseModsWhileStartupSyncs =
    workspaceView === 'mods' &&
    phase === 'syncing' &&
    startupRecoveryGameId === selectedGameId &&
    requestedGameId === null &&
    Boolean(selectedGame) &&
    activeGame?.id === selectedGameId;
  const loadingPage =
    !isDemoMode &&
    selectedGameId &&
    gameWorkspaceView &&
    phase !== 'ready' &&
    !canReadDashboard &&
    !canBrowseModsWhileStartupSyncs ? (
      <GameIndexingOverlay
        gameName={selectedGame?.name ?? selectedGameId}
        progress={progress}
        snapshotProgress={backgroundIndexingStatus.snapshotProgressByGame.get(selectedGameId)}
        backgroundPhase={backgroundIndexingStatus.gamesById.get(selectedGameId)?.phase}
        phase={phase}
        error={activation?.error}
        onRetry={() => {
          void switchGame(selectedGameId).catch((error: unknown) => {
            console.error('Failed to retry game indexing', error);
          });
        }}
      />
    ) : undefined;
  const syncBanner =
    !isDemoMode && canBrowseModsWhileStartupSyncs ? (
      <div
        data-testid="mods-background-sync-banner"
        className="pointer-events-none fixed left-1/2 top-[calc(var(--workspace-topbar-height)+0.5rem)] z-30 -translate-x-1/2"
      >
        <div className="flex items-center gap-2 rounded-full border border-base-content/15 bg-base-200/95 px-3 py-1 text-xs font-medium text-base-content/80 shadow-sm backdrop-blur">
          <span className="loading loading-spinner loading-xs text-primary" aria-hidden="true" />
          <span>{t('layout:fallback.syncing_disk_changes', 'Syncing disk changes…')}</span>
        </div>
      </div>
    ) : undefined;

  return (
    <>
      <AppShell
        workspaceView={workspaceView}
        selectedObjectFolderPath={selectedObjectFolderPath}
        topBar={
          <TopBar launchBar={<LaunchBar />} contextControls={<CollectionContextControls />} />
        }
        runtimeHosts={
          <>
            {idleWizardsReady && (
              <Suspense fallback={null}>
                <ImportBatchWizardHost />
              </Suspense>
            )}
            {!isDemoMode && (
              <>
                <ExternalChangeHandler />
                {idleWizardsReady && (
                  <Suspense fallback={null}>
                    <ObjectClassificationWizardHost />
                  </Suspense>
                )}
              </>
            )}
          </>
        }
        syncBanner={syncBanner}
        loadingPage={loadingPage}
        dashboard={
          workspaceView === 'dashboard'
            ? deferWorkspaceContent(<Dashboard />, 'dashboard')
            : undefined
        }
        collections={
          workspaceView === 'collections'
            ? deferWorkspaceContent(<CollectionsPage />, 'collections')
            : undefined
        }
        history={
          workspaceView === 'history'
            ? deferWorkspaceContent(<HistoryPage />, 'history')
            : undefined
        }
        settings={
          workspaceView === 'settings'
            ? deferWorkspaceContent(<SettingsPage />, 'settings')
            : undefined
        }
        discover={
          workspaceView === 'discover'
            ? deferWorkspaceContent(<DiscoverPage />, 'discover')
            : undefined
        }
        browser={
          workspaceView === 'browser'
            ? deferWorkspaceContent(<BrowserPage />, 'browser')
            : undefined
        }
        downloads={
          workspaceView === 'downloads'
            ? deferWorkspaceContent(<DownloadsPage />, 'downloads')
            : undefined
        }
        storageOptimizer={
          workspaceView === 'storage-optimizer'
            ? deferWorkspaceContent(<StorageOptimizerPage />, 'storage-optimizer')
            : undefined
        }
        diagnostics={
          workspaceView === 'diagnostics'
            ? deferWorkspaceContent(<DiagnosticsPage />, 'diagnostics')
            : undefined
        }
        modInbox={
          workspaceView === 'mod-inbox'
            ? deferWorkspaceContent(<ModInboxPage />, 'mod-inbox')
            : undefined
        }
        modConflicts={
          workspaceView === 'mod-conflicts'
            ? deferWorkspaceContent(<ConflictReportPage />, 'mod-conflicts')
            : undefined
        }
        folderConflicts={
          workspaceView === 'folder-conflicts'
            ? deferWorkspaceContent(<ConflictReportPage />, 'folder-conflicts')
            : undefined
        }
        objectList={
          workspaceView === 'mods'
            ? deferWorkspaceContent(<ObjectList />, 'mods-sidebar')
            : undefined
        }
        folderGrid={
          workspaceView === 'mods' && selectedObjectFolderPath
            ? deferWorkspaceContent(<FolderGrid />, 'mods-grid')
            : undefined
        }
        previewPanel={
          workspaceView === 'mods'
            ? deferWorkspaceContent(<PreviewPanel />, 'mods-preview')
            : undefined
        }
        explorerEmptyState={
          workspaceView === 'mods' && !selectedObjectFolderPath
            ? deferWorkspaceContent(<ExplorerEmptyState />, 'mods-grid')
            : undefined
        }
      />
    </>
  );
}

export default function App() {
  useThemeRuntime();
  useDeepLinkListener();
  useGlobalUrlPaste(!isDemoMode);
  useQuickUndoShortcut(!isDemoMode);
  const queryClient = useQueryClient();
  const { settings } = useSettingsValue();
  useCliGameSwitchListener(queryClient);

  useEffect(() => {
    if (isDemoMode || !settings || settings.games.length === 0) return;
    const timer = window.setTimeout(() => {
      void useAppUpdaterStore.getState().checkForUpdate({ silent: true });
    }, 3000);
    return () => window.clearTimeout(timer);
  }, [settings]);

  useEffect(() => {
    if (settings?.language && i18n.language !== settings.language) {
      changeAppLanguage(settings.language).catch(console.error);
    }
  }, [settings?.language]);

  useEffect(() => {
    setFrontendTelemetryEnabled(settings?.diagnostics?.telemetry_enabled ?? false);
  }, [settings?.diagnostics?.telemetry_enabled]);

  return (
    <LiquidThemeProvider>
      <div className="flex flex-col h-screen bg-base-100 text-base-content overflow-hidden font-sans antialiased selection:bg-primary selection:text-primary-content">
        <AppRouter />
        <AppGlobalOverlays />
      </div>
    </LiquidThemeProvider>
  );
}
