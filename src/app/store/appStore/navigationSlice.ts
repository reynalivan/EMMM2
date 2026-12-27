import type { AppSliceCreator } from './sliceTypes';

export type WorkspaceView =
  | 'dashboard'
  | 'mods'
  | 'mod-inbox'
  | 'collections'
  | 'history'
  | 'settings'
  | 'discover'
  | 'browser'
  | 'downloads'
  | 'storage-optimizer'
  | 'diagnostics'
  | 'mod-conflicts'
  | 'folder-conflicts';
export type MobilePane = 'sidebar' | 'grid' | 'details';
export type SettingsTab =
  | 'general'
  | 'games'
  | 'catalog'
  | 'browser'
  | 'privacy'
  | 'hotkeys'
  | 'keyviewer'
  | 'ai'
  | 'maintenance'
  | 'integrations'
  | 'logs';

export interface PendingDiscoverModTarget {
  modId: number;
  fileId: number | null;
  gameHint: string | null;
  nonce: number;
}

export interface PendingLaunchSetupTarget {
  gameId: string;
  mode: 'standalone' | 'xxmi_managed';
  nonce: number;
}

export interface BrowserReturnContext {
  view: 'discover';
  reason: 'gb-auth' | 'mod-page';
  tabId: string | null;
}

export interface NavigationSlice {
  // Navigation State
  workspaceView: WorkspaceView;
  previousWorkspaceView: WorkspaceView | null;
  isAppMenuOpen: boolean;
  settingsTab: SettingsTab;
  currentPath: string[];
  pendingDiscoverMod: PendingDiscoverModTarget | null;
  pendingLaunchSetup: PendingLaunchSetupTarget | null;
  browserReturnContext: BrowserReturnContext | null;

  // Mobile Navigation State
  mobileActivePane: MobilePane;

  // Context-Aware Selection
  activePane: 'objectList' | 'folderGrid';

  setWorkspaceView: (view: WorkspaceView) => void;
  setAppMenuOpen: (open: boolean) => void;
  setSettingsTab: (tab: SettingsTab) => void;
  setCurrentPath: (path: string[]) => void;
  setMobilePane: (pane: MobilePane) => void;
  setActivePane: (pane: 'objectList' | 'folderGrid') => void;
  openDiscoverModTarget: (modId: number, fileId?: number | null, gameHint?: string | null) => void;
  clearPendingDiscoverMod: () => void;
  openLaunchSetup: (gameId: string, mode: 'standalone' | 'xxmi_managed') => void;
  clearPendingLaunchSetup: () => void;
  openBrowserWithReturn: (context: BrowserReturnContext) => void;
  returnFromBrowser: () => void;
  clearBrowserReturnContext: () => void;
}

export const createNavigationSlice: AppSliceCreator<NavigationSlice> = (set) => ({
  workspaceView: 'dashboard',
  previousWorkspaceView: null,
  isAppMenuOpen: false,
  settingsTab: 'general',
  currentPath: [],
  pendingDiscoverMod: null,
  pendingLaunchSetup: null,
  browserReturnContext: null,
  mobileActivePane: 'sidebar',
  activePane: 'objectList',

  setWorkspaceView: (view) =>
    set((state) => {
      const tracksBackView = view === 'history' || view === 'downloads';
      return {
        workspaceView: view,
        previousWorkspaceView:
          tracksBackView && state.workspaceView !== view
            ? state.workspaceView
            : tracksBackView
              ? state.previousWorkspaceView
              : null,
        isAppMenuOpen: false,
        browserReturnContext: view === 'browser' ? state.browserReturnContext : null,
      };
    }),
  setAppMenuOpen: (open) => set({ isAppMenuOpen: open }),
  setSettingsTab: (tab) => set({ settingsTab: tab }),
  setCurrentPath: (path) => set({ currentPath: path }),
  setMobilePane: (pane) => set({ mobileActivePane: pane }),
  setActivePane: (pane) => set({ activePane: pane }),
  openDiscoverModTarget: (modId, fileId = null, gameHint = null) =>
    set({
      workspaceView: 'discover',
      isAppMenuOpen: false,
      browserReturnContext: null,
      pendingDiscoverMod: { modId, fileId, gameHint, nonce: Date.now() },
    }),
  clearPendingDiscoverMod: () => set({ pendingDiscoverMod: null }),
  openLaunchSetup: (gameId, mode) =>
    set({
      workspaceView: 'settings',
      settingsTab: 'games',
      isAppMenuOpen: false,
      pendingLaunchSetup: { gameId, mode, nonce: Date.now() },
    }),
  clearPendingLaunchSetup: () => set({ pendingLaunchSetup: null }),
  openBrowserWithReturn: (context) =>
    set({
      workspaceView: 'browser',
      isAppMenuOpen: false,
      browserReturnContext: context,
    }),
  returnFromBrowser: () =>
    set((state) => ({
      workspaceView: state.browserReturnContext?.view ?? 'discover',
      isAppMenuOpen: false,
      browserReturnContext: null,
    })),
  clearBrowserReturnContext: () => set({ browserReturnContext: null }),
});
