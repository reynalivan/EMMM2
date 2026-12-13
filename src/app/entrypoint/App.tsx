import { lazy, Suspense, type ReactNode, useEffect, useRef, useState } from 'react';
import { useLocation, useNavigate, Routes, Route, Navigate } from 'react-router-dom';
import { FaroRoutes } from '@grafana/faro-react';
import { useQueryClient } from '@tanstack/react-query';
import { initLogger } from '@/shared/lib/logger';
import { useAppStore } from '@/app/store';
import { useActiveGame } from '@/entities/game';
import { LiquidThemeProvider, useSettings } from '@/entities/settings';
import i18n, { changeAppLanguage } from '@/shared/i18n/config';
import { DynamicThemeInjector, useThemeRuntime } from '@/pages/settings';
import type { PipelineTask } from '@/entities/task';
import { CollectionContextControls, RecoveryDialog } from '@/pages/collections';
import { commands } from '@/shared/api/tauri/bindings';
import { publishQueryScopes } from '@/shared/lib/queryRefresh';
import { setFrontendTelemetryEnabled } from '@/shared/lib/telemetry';
import { dismissSplash } from '@/shared/lib/dismissSplash';
import { isDemoMode } from '@/shared/lib/appMode';
import { DiagnosticsErrorDialog } from '@/shared/ui/components/ui/DiagnosticsErrorDialog';
import { CrashRecoveryDialog } from '@/shared/ui/components/ui/CrashRecoveryDialog';
import { AppShell } from '@/widgets/app-shell';
import { GameIndexingOverlay, TopBar } from '@/widgets/top-bar';
import { ExternalChangeHandler } from '@/features/file-watcher';
import { HotkeyNoticeHost } from '@/features/hotkey-feedback';
import { ImportBatchWizardHost } from '@/features/import-batches';
import { ObjectClassificationWizardHost } from '@/features/match-wizard';
import { LaunchBar } from '@/widgets/launch-bar';
import { DownloadConfirmationHost } from '@/pages/browser';
import {
  FolderConflictManager,
  RenameConfirmationManager,
  WorkspaceSourceUnavailableDialog,
} from '@/widgets/mod-explorer';

const Dashboard = lazy(() => import('@/pages/dashboard/Dashboard'));
const CollectionsPage = lazy(() => import('@/pages/collections/CollectionsPage'));
const SettingsPage = lazy(() => import('@/pages/settings/SettingsPage'));
const ModInboxPage = lazy(() => import('@/pages/mod-inbox/ModInboxPage'));
const ConflictReportPage = lazy(() => import('@/pages/conflicts/ConflictReportPage'));
const StorageOptimizerPage = lazy(() => import('@/features/scanner/StorageOptimizerPage'));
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

function WorkspaceContentFallback() {
  return <div className="h-full" aria-busy="true" />;
}

function deferWorkspaceContent(content: ReactNode) {
  return <Suspense fallback={<WorkspaceContentFallback />}>{content}</Suspense>;
}

function AppRouter() {
  const navigate = useNavigate();
  const location = useLocation();
  const startupPath = useRef(location.pathname);
  const startupStarted = useRef(false);
  const queryClient = useQueryClient();
  const [pendingTasks, setPendingTasks] = useState<PipelineTask[]>([]);
  const [isCheckingRecovery, setIsCheckingRecovery] = useState(true);

  useEffect(() => {
    if (startupStarted.current) return;
    startupStarted.current = true;
    if (isDemoMode) {
      if (startupPath.current !== '/welcome') {
        navigate('/dashboard', { replace: true });
      }
      dismissSplash();
      setIsCheckingRecovery(false);
      return;
    }

    initLogger().catch(console.error);

    // Passive startup must not rename anything on disk.
    // Only recovery resume or apply_collection may perform physical renames.
    // Disk Reconcile at boot is read/projection-only.
    // Run recovery check first
    commands
      .appStartupCheck()
      .then((tasks: PipelineTask[]) => {
        if (tasks && (tasks as PipelineTask[]).length > 0) {
          setPendingTasks(tasks as PipelineTask[]);
          dismissSplash();
          return;
        }
        return checkConfigStatus();
      })
      .catch((e: unknown) => {
        console.error('Failed recovery check:', e);
        return checkConfigStatus(); // fallback
      })
      .finally(() => {
        setIsCheckingRecovery(false);
      });

    function checkConfigStatus(): Promise<void> {
      // Check config status
      return commands
        .checkConfigStatus()
        .then((configStatus) => {
          if (configStatus !== 'HasConfig') {
            navigate('/welcome', { replace: true });
            dismissSplash();
            return;
          }
          return useAppStore
            .getState()
            .initStore()
            .then(() => {
              navigate('/dashboard', { replace: true });
            })
            .catch((e) => {
              console.error('Failed to init store:', e);
              navigate('/dashboard', { replace: true });
            })
            .finally(() => {
              dismissSplash();
            });
        })
        .catch(() => {
          // Fallback for frontend-only dev mode
          console.warn('Backend not detected, defaulting to Welcome');
          navigate('/welcome', { replace: true });
          dismissSplash();
        });
    }
  }, [navigate]);

  if (isCheckingRecovery) {
    return (
      <div className="h-screen w-screen flex items-center justify-center bg-base-100">
        <span className="loading loading-spinner text-primary loading-lg"></span>
      </div>
    );
  }

  if (pendingTasks.length > 0) {
    return (
      <div className="h-screen w-screen bg-base-100 overflow-hidden relative">
        <RecoveryDialog
          tasks={pendingTasks}
          onResolved={(remainingTasks) => {
            setPendingTasks(remainingTasks);
            if (remainingTasks.length > 0) {
              return;
            }

            navigate('/dashboard', { replace: true });
            void useAppStore.getState().initStore().catch(console.error);
          }}
        />
      </div>
    );
  }

  return (
    <FaroRoutes routesComponent={Routes}>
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
                  await useAppStore.getState().setActiveGameId(games[0].id, {
                    deferWorkspacePrefetch: true,
                    requireActivationStatusListener: true,
                  });
                  await waitForGameActivationReady(games[0].id);
                }
                await startBackgroundIndexing();
                navigate('/dashboard', { replace: true });

                // These are cache warmers, not navigation prerequisites. Calling
                // initStore after the active ID is published also avoids a second
                // set_active_game command for the newly indexed first game.
                void Promise.all([
                  publishQueryScopes(queryClient, ['settings', 'dashboard']),
                  useAppStore.getState().initStore(),
                ]).catch((error: unknown) => {
                  console.error('Failed to finish onboarding dashboard hydration', error);
                });
              }}
            />
          </Suspense>
        }
      />
      <Route path="/dashboard" element={<DashboardWorkspace />} />
      <Route path="*" element={<Navigate to="/dashboard" replace />} />
    </FaroRoutes>
  );
}

export function DashboardWorkspace() {
  const workspaceView = useAppStore((state) => state.workspaceView);
  const selectedObjectFolderPath = useAppStore((state) => state.selectedObjectFolderPath);
  const activeGameId = useAppStore((state) => state.activeGameId);
  const requestedGameId = useAppStore((state) => state.requestedGameId);
  const startupRecoveryGameId = useAppStore((state) => state.startupRecoveryGameId);
  const { games } = useActiveGame();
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
  const loadingPage =
    !isDemoMode && selectedGameId && gameWorkspaceView && phase !== 'ready' && !canReadDashboard ? (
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
            <ImportBatchWizardHost />
            {!isDemoMode && (
              <>
                <ExternalChangeHandler />
                <ObjectClassificationWizardHost />
              </>
            )}
          </>
        }
        loadingPage={loadingPage}
        dashboard={deferWorkspaceContent(<Dashboard />)}
        collections={deferWorkspaceContent(<CollectionsPage />)}
        settings={deferWorkspaceContent(<SettingsPage />)}
        browser={deferWorkspaceContent(<BrowserPage />)}
        downloads={deferWorkspaceContent(<DownloadsPage />)}
        storageOptimizer={deferWorkspaceContent(<StorageOptimizerPage />)}
        modInbox={deferWorkspaceContent(<ModInboxPage />)}
        modConflicts={deferWorkspaceContent(<ConflictReportPage />)}
        folderConflicts={deferWorkspaceContent(<ConflictReportPage />)}
        objectList={deferWorkspaceContent(<ObjectList />)}
        folderGrid={deferWorkspaceContent(<FolderGrid />)}
        previewPanel={deferWorkspaceContent(<PreviewPanel />)}
        explorerEmptyState={deferWorkspaceContent(<ExplorerEmptyState />)}
      />
    </>
  );
}

import { ToastContainer } from '@/shared/ui/toast';
import { waitForGameActivationReady } from './waitForGameActivationReady';
import { FileInUseDialog } from '@/features/file-watcher';
import {
  WorkspaceParentEnableDialogHost,
  useBackgroundIndexingStatus,
  useGameSwitch,
} from '@/features/workspace-runtime';

export default function App() {
  useThemeRuntime();
  const { settings } = useSettings();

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
        <DynamicThemeInjector />
        <ToastContainer />
        {!isDemoMode && (
          <>
            <DownloadConfirmationHost />
            <HotkeyNoticeHost />
            <FolderConflictManager />
            <RenameConfirmationManager />
            <FileInUseDialog />
            <WorkspaceSourceUnavailableDialog />
            <WorkspaceParentEnableDialogHost />
            <DiagnosticsErrorDialog />
            <CrashRecoveryDialog />
          </>
        )}
      </div>
    </LiquidThemeProvider>
  );
}
