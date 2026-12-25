import type { ReactNode } from 'react';
import { ErrorBoundary } from '@/shared/ui/components/ui/ErrorBoundary';
import ResizableWorkspace from './ResizableWorkspace';

export type AppShellView =
  | 'dashboard'
  | 'collections'
  | 'history'
  | 'settings'
  | 'discover'
  | 'browser'
  | 'downloads'
  | 'storage-optimizer'
  | 'diagnostics'
  | 'mod-conflicts'
  | 'folder-conflicts'
  | 'mod-inbox'
  | 'mods';

export interface AppShellProps {
  workspaceView?: AppShellView;
  selectedObjectFolderPath?: string | null;
  topBar?: ReactNode;
  runtimeHosts?: ReactNode;
  syncBanner?: ReactNode;
  loadingPage?: ReactNode;
  dashboard?: ReactNode;
  collections?: ReactNode;
  history?: ReactNode;
  settings?: ReactNode;
  discover?: ReactNode;
  browser?: ReactNode;
  downloads?: ReactNode;
  storageOptimizer?: ReactNode;
  diagnostics?: ReactNode;
  modInbox?: ReactNode;
  modConflicts?: ReactNode;
  folderConflicts?: ReactNode;
  objectList?: ReactNode;
  folderGrid?: ReactNode;
  previewPanel?: ReactNode;
  explorerEmptyState?: ReactNode;
}

export default function AppShell({
  workspaceView = 'dashboard',
  selectedObjectFolderPath = null,
  topBar,
  runtimeHosts,
  syncBanner,
  loadingPage,
  dashboard,
  collections,
  history,
  settings,
  discover,
  browser,
  downloads,
  storageOptimizer,
  diagnostics,
  modInbox,
  modConflicts,
  folderConflicts,
  objectList,
  folderGrid,
  previewPanel,
  explorerEmptyState,
}: AppShellProps) {
  const content = loadingPage ? (
    loadingPage
  ) : workspaceView === 'dashboard' ? (
    dashboard
  ) : workspaceView === 'collections' ? (
    collections
  ) : workspaceView === 'history' ? (
    <div className="h-full overflow-hidden bg-base-100/85 pt-[var(--workspace-topbar-height)]">
      {history}
    </div>
  ) : workspaceView === 'settings' ? (
    settings
  ) : workspaceView === 'discover' ? (
    <div className="h-full overflow-hidden bg-base-100/85 pt-[var(--workspace-topbar-height)]">
      {discover}
    </div>
  ) : workspaceView === 'browser' ? (
    <div className="h-full overflow-hidden bg-base-100/85 pt-[var(--workspace-topbar-height)]">
      {browser}
    </div>
  ) : workspaceView === 'downloads' ? (
    downloads
  ) : workspaceView === 'storage-optimizer' ? (
    storageOptimizer
  ) : workspaceView === 'diagnostics' ? (
    diagnostics
  ) : workspaceView === 'mod-inbox' ? (
    modInbox
  ) : workspaceView === 'mod-conflicts' ? (
    modConflicts
  ) : workspaceView === 'folder-conflicts' ? (
    folderConflicts
  ) : (
    <ResizableWorkspace
      leftPanel={objectList}
      mainPanel={
        selectedObjectFolderPath ? <ErrorBoundary>{folderGrid}</ErrorBoundary> : explorerEmptyState
      }
      rightPanel={previewPanel}
    />
  );

  return (
    <div
      data-testid="dashboard-layout"
      data-workspace-view={workspaceView}
      className="flex flex-col h-screen overflow-hidden bg-base-100 font-sans text-base-content selection:bg-primary/20 relative"
    >
      <div className="app-theme-background" aria-hidden="true" />
      <div className="app-theme-background-dim" aria-hidden="true" />
      {runtimeHosts}
      {topBar}
      <main
        id="workspace-main"
        data-testid="workspace-content"
        className="relative min-h-0 flex-1 overflow-hidden"
      >
        {syncBanner}
        <ErrorBoundary>{content}</ErrorBoundary>
      </main>
    </div>
  );
}
