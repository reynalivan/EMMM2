import { lazy, Suspense, useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useAppStore } from '@/app/store';
import { useActionBarStore } from '@/shared/model/actionBarStore';
import { useActiveGame } from '@/entities/game';
import type { QuickSwitcherAction } from '@/features/quick-switcher';
import { openConflictModal } from '@/features/conflict-report';
import { DynamicThemeInjector } from '@/pages/settings';
import { commands } from '@/shared/api/tauri/bindings';
import { isDemoMode } from '@/shared/lib/appMode';
import { useIdleReady } from '@/shared/lib/hooks/useIdleReady';
import { PersistentActionBar } from '@/shared/ui/components/PersistentActionBar';
import { ToastContainer } from '@/shared/ui/toast';
import { ConflictModalHost } from './ConflictModalHost';

const LogDrawer = lazy(() =>
  import('@/widgets/app-shell/LogDrawer').then((m) => ({ default: m.LogDrawer })),
);
const KeysheetModal = lazy(() =>
  import('@/features/hotkey-feedback').then((m) => ({ default: m.KeysheetModal })),
);
const HotkeyNoticeHost = lazy(() =>
  import('@/features/hotkey-feedback').then((m) => ({ default: m.HotkeyNoticeHost })),
);
const QuickSwitcherModal = lazy(() =>
  import('@/features/quick-switcher').then((m) => ({ default: m.QuickSwitcherModal })),
);
const TextureToolsModal = lazy(() =>
  import('@/features/texture-tools').then((m) => ({ default: m.TextureToolsModal })),
);
const ConflictBisectModal = lazy(() =>
  import('@/features/conflict-bisect').then((m) => ({ default: m.ConflictBisectModal })),
);
const DownloadConfirmationHost = lazy(() =>
  import('@/pages/browser').then((m) => ({ default: m.DownloadConfirmationHost })),
);
const DownloadRuntimeObserver = lazy(() =>
  import('@/pages/browser').then((m) => ({ default: m.DownloadRuntimeObserver })),
);
const DiscoverInstallRuntimeObserver = lazy(() =>
  import('@/pages/discover').then((m) => ({ default: m.DiscoverInstallRuntimeObserver })),
);
const FolderConflictManager = lazy(() =>
  import('@/widgets/mod-explorer').then((m) => ({ default: m.FolderConflictManager })),
);
const RenameConfirmationManager = lazy(() =>
  import('@/widgets/mod-explorer').then((m) => ({ default: m.RenameConfirmationManager })),
);
const WorkspaceSourceUnavailableDialog = lazy(() =>
  import('@/widgets/mod-explorer').then((m) => ({ default: m.WorkspaceSourceUnavailableDialog })),
);
const FileInUseDialog = lazy(() =>
  import('@/features/file-watcher/dialogs/FileInUseDialog').then((m) => ({
    default: m.FileInUseDialog,
  })),
);
const ModStudioModalHost = lazy(() =>
  import('@/features/mod-studio').then((m) => ({ default: m.ModStudioModalHost })),
);
const WorkspaceParentEnableDialogHost = lazy(() =>
  import('@/features/workspace-runtime/components/WorkspaceParentEnableDialogHost').then((m) => ({
    default: m.WorkspaceParentEnableDialogHost,
  })),
);
const DiagnosticsErrorDialog = lazy(() =>
  import('@/shared/ui/components/ui/DiagnosticsErrorDialog').then((m) => ({
    default: m.DiagnosticsErrorDialog,
  })),
);
const CrashRecoveryDialog = lazy(() =>
  import('@/shared/ui/components/ui/CrashRecoveryDialog').then((m) => ({
    default: m.CrashRecoveryDialog,
  })),
);

export function AppGlobalOverlays() {
  const { t } = useTranslation('common');
  const activeGameId = useAppStore((s) => s.activeGameId);
  const workspaceDialogKind = useAppStore((s) => s.workspaceDialogState?.kind ?? 'none');
  const { activeGame } = useActiveGame();
  const setWorkspaceView = useAppStore((s) => s.setWorkspaceView);
  const setSettingsTab = useAppStore((s) => s.setSettingsTab);
  const setActiveGameId = useAppStore((s) => s.setActiveGameId);
  const idleHostsReady = useIdleReady(1500);
  const [textureToolsOpen, setTextureToolsOpen] = useState(false);
  const [bisectOpen, setBisectOpen] = useState(false);
  const upsertActionNotice = useActionBarStore((s) => s.upsertNotice);
  const removeActionNotice = useActionBarStore((s) => s.removeNotice);
  const activeRuntimeSync = useAppStore((s) =>
    s.activeGameId ? s.runtimeSyncByGame[s.activeGameId] : undefined,
  );

  useEffect(() => {
    if (isDemoMode) return;
    if (activeRuntimeSync?.phase === 'needs_manual_reload') {
      removeActionNotice('runtime-sync-failed');
      upsertActionNotice({
        id: 'runtime-sync-manual-reload',
        tone: 'warning',
        message:
          activeRuntimeSync.message ??
          t('runtime_sync.manual_reload', 'Mods updated. Press Reload to apply them in-game.'),
        actionLabel: t('actions.reload', 'Reload'),
        onAction: async () => {
          await commands.reloadGameConfigConfirmed();
          removeActionNotice('runtime-sync-manual-reload');
        },
        dismissible: true,
      });
      return;
    }
    if (activeRuntimeSync?.phase === 'failed') {
      removeActionNotice('runtime-sync-manual-reload');
      upsertActionNotice({
        id: 'runtime-sync-failed',
        tone: 'error',
        message:
          activeRuntimeSync.message ?? t('runtime_sync.failed', "Couldn't refresh mods in-game."),
        actionLabel: t('actions.retry', 'Try again'),
        onAction: async () => {
          await commands.reloadGameConfigConfirmed();
          removeActionNotice('runtime-sync-failed');
        },
        dismissible: true,
      });
      return;
    }
    removeActionNotice('runtime-sync-manual-reload');
    removeActionNotice('runtime-sync-failed');
  }, [activeRuntimeSync, removeActionNotice, t, upsertActionNotice]);

  useEffect(() => {
    if (isDemoMode) return;
    if (typeof commands.getElevationStatus !== 'function') return;
    let active = true;
    void commands
      .getElevationStatus()
      .then((elevated) => {
        if (!active || !elevated) return;
        upsertActionNotice({
          id: 'windows-elevated-admin',
          tone: 'warning',
          message: t('elevation.warning', 'Drag-and-drop is blocked while running as Admin.'),
          actionLabel: t('elevation.relaunch', 'Restart normally'),
          onAction: async () => {
            await commands.relaunchUnelevated();
          },
          dismissible: true,
        });
      })
      .catch(() => {
        // Ignore elevation check failures on unsupported environments.
      });
    return () => {
      active = false;
    };
  }, [t, upsertActionNotice]);

  const quickActions = useMemo<QuickSwitcherAction[]>(() => {
    if (!activeGame) return [];
    return [
      {
        id: 'shrink-dds',
        label: t('texture_tools.open'),
        keywords: ['dds', 'texture', 'shrink', 'resize', 'vram'],
        onSelect: () => setTextureToolsOpen(true),
      },
      {
        id: 'bisect-mod',
        label: t('bisect.start'),
        keywords: ['bisect', 'broken', 'conflict', 'troubleshoot', 'konflik'],
        onSelect: () => setBisectOpen(true),
      },
    ];
  }, [activeGame, t]);

  return (
    <>
      <DynamicThemeInjector />
      <ToastContainer />
      <PersistentActionBar />
      <ConflictModalHost />
      <Suspense fallback={null}>
        {activeGame && textureToolsOpen && (
          <TextureToolsModal
            open={textureToolsOpen}
            gameId={activeGame.id}
            targetPath={activeGame.mod_path}
            onClose={() => setTextureToolsOpen(false)}
          />
        )}
        {activeGame && bisectOpen && (
          <ConflictBisectModal
            open={bisectOpen}
            gameId={activeGame.id}
            scope="mod"
            rootPath={activeGame.mod_path}
            onClose={() => setBisectOpen(false)}
          />
        )}
        {!isDemoMode && workspaceDialogKind === 'folderConflicts' && <FolderConflictManager />}
        {!isDemoMode && workspaceDialogKind === 'renameConfirmations' && (
          <RenameConfirmationManager />
        )}
        {!isDemoMode && workspaceDialogKind === 'fileInUse' && <FileInUseDialog />}
        {!isDemoMode && workspaceDialogKind === 'sourceRecovery' && (
          <WorkspaceSourceUnavailableDialog />
        )}
        {!isDemoMode && workspaceDialogKind === 'folderEnableParent' && (
          <WorkspaceParentEnableDialogHost />
        )}
      </Suspense>
      {idleHostsReady && (
        <Suspense fallback={null}>
          <KeysheetModal />
          <QuickSwitcherModal
            activeGameId={activeGameId}
            actions={quickActions}
            onNavigateView={(view) => {
              if (view === 'mod-conflicts') {
                openConflictModal();
                return;
              }
              setWorkspaceView(view);
            }}
            onNavigateSettingsTab={setSettingsTab}
            onSwitchGame={(gameId) => void setActiveGameId(gameId)}
          />
          <LogDrawer />
          {!isDemoMode && (
            <>
              <DownloadConfirmationHost />
              <DownloadRuntimeObserver />
              <DiscoverInstallRuntimeObserver />
              <HotkeyNoticeHost />
              <ModStudioModalHost />
              <DiagnosticsErrorDialog />
              <CrashRecoveryDialog />
            </>
          )}
        </Suspense>
      )}
    </>
  );
}
