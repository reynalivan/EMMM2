import { create } from 'zustand';

export interface BrowserTab {
  id: string; // The webview label
  url: string;
  title: string;
  /** A local Discover start page with no native WebView backing it. */
  isNewTab?: boolean;
  /** Native WebView favicon URL when the page exposes one. */
  favicon?: string | null;
  /** Native WebView zoom factor, isolated to this tab. */
  zoom?: number;
  /** True while the native WebView reports an in-flight navigation. */
  isLoading?: boolean;
}

export function createNewBrowserTab(): BrowserTab {
  return {
    id: `new-tab-${crypto.randomUUID()}`,
    url: '',
    title: '',
    isNewTab: true,
  };
}

export interface BrowserSession {
  gameId: string | null;
  generation: number;
}

interface BrowserStore extends BrowserSession {
  /** The open browser tabs backing the MultiWebview */
  gameId: string | null;
  tabs: BrowserTab[];
  activeTabId: string | null;
  recentlyClosedTabs: BrowserTab[];

  addTab: (tab: BrowserTab, owner?: BrowserSession) => boolean;
  replaceTab: (id: string, tab: BrowserTab, owner?: BrowserSession) => boolean;
  removeTab: (id: string) => void;
  recordClosedTab: (tab: BrowserTab) => void;
  removeLastClosedTab: () => void;
  setActiveTab: (id: string) => void;
  updateTab: (id: string, updates: Partial<BrowserTab>) => void;
  setGameContext: (gameId: string | null) => void;

  /** Whether the Download Manager slide-in panel is open. */
  isDownloadPanelOpen: boolean;
  /** Whether the app-level download confirmation modal is open. */
  isDownloadConfirmationOpen: boolean;
  /** Outgoing game webview tabs kept hidden until their active download ids terminate. */
  hiddenActiveDownloadTabs: Record<string, string[]>;

  toggleDownloadPanel: () => void;
  openDownloadPanel: () => void;
  closeDownloadPanel: () => void;
  setDownloadConfirmationOpen: (open: boolean) => void;
  markHiddenActiveDownloadTab: (tabLabel: string, downloadIds: string[]) => void;
  completeHiddenActiveDownload: (downloadId: string) => string[];
}

export const useBrowserStore = create<BrowserStore>()((set, get) => ({
  gameId: null,
  generation: 0,
  tabs: [],
  activeTabId: null,
  recentlyClosedTabs: [],

  addTab: (tab, owner) => {
    if (owner && !ownsSession(get(), owner)) return false;
    set((s) => ({
      tabs: [...s.tabs, tab],
      activeTabId: tab.id,
    }));
    return true;
  },

  replaceTab: (id, tab, owner) => {
    if (owner && !ownsSession(get(), owner)) return false;
    if (!get().tabs.some((current) => current.id === id)) return false;
    set((s) => ({
      tabs: s.tabs.map((current) => (current.id === id ? tab : current)),
      activeTabId: s.activeTabId === id ? tab.id : s.activeTabId,
    }));
    return true;
  },

  removeTab: (id) =>
    set((s) => {
      const remainingTabs = s.tabs.filter((t) => t.id !== id);
      const nextTabs = remainingTabs.length > 0 ? remainingTabs : [createNewBrowserTab()];
      let nextActive = s.activeTabId;
      // If we closed the active tab, pick the previous one
      if (nextActive === id && nextTabs.length > 0) {
        nextActive = nextTabs[nextTabs.length - 1].id;
      } else if (nextTabs.length === 0) {
        nextActive = null;
      }
      return { tabs: nextTabs, activeTabId: nextActive };
    }),

  recordClosedTab: (tab) => {
    if (tab.isNewTab || !tab.url) return;
    set((state) => ({
      recentlyClosedTabs: [{ ...tab, isLoading: false }, ...state.recentlyClosedTabs].slice(0, 10),
    }));
  },

  removeLastClosedTab: () =>
    set((state) => ({
      recentlyClosedTabs: state.recentlyClosedTabs.slice(1),
    })),

  setActiveTab: (id) => set({ activeTabId: id }),

  updateTab: (id, updates) =>
    set((s) => ({
      tabs: s.tabs.map((t) => (t.id === id ? { ...t, ...updates } : t)),
    })),

  setGameContext: (gameId) =>
    set((state) =>
      state.gameId === gameId
        ? state
        : {
            gameId,
            generation: state.generation + 1,
            tabs: [],
            activeTabId: null,
            recentlyClosedTabs: [],
          },
    ),

  isDownloadPanelOpen: false,
  isDownloadConfirmationOpen: false,
  hiddenActiveDownloadTabs: {},

  toggleDownloadPanel: () => set((s) => ({ isDownloadPanelOpen: !s.isDownloadPanelOpen })),
  openDownloadPanel: () => set({ isDownloadPanelOpen: true }),
  closeDownloadPanel: () => set({ isDownloadPanelOpen: false }),
  setDownloadConfirmationOpen: (open) => set({ isDownloadConfirmationOpen: open }),
  markHiddenActiveDownloadTab: (tabLabel, downloadIds) =>
    set((s) => {
      if (downloadIds.length === 0) return s;
      const existing = s.hiddenActiveDownloadTabs[tabLabel] ?? [];
      const merged = Array.from(new Set([...existing, ...downloadIds]));
      return {
        hiddenActiveDownloadTabs: {
          ...s.hiddenActiveDownloadTabs,
          [tabLabel]: merged,
        },
      };
    }),
  completeHiddenActiveDownload: (downloadId) => {
    const current = get().hiddenActiveDownloadTabs;
    const readyToClose: string[] = [];
    let changed = false;
    const next: Record<string, string[]> = {};
    for (const [tabLabel, ids] of Object.entries(current)) {
      if (!ids.includes(downloadId)) {
        next[tabLabel] = ids;
        continue;
      }
      changed = true;
      const remaining = ids.filter((id) => id !== downloadId);
      if (remaining.length === 0) {
        readyToClose.push(tabLabel);
      } else {
        next[tabLabel] = remaining;
      }
    }
    if (changed) {
      set({ hiddenActiveDownloadTabs: next });
    }
    return readyToClose;
  },
}));

function ownsSession(current: BrowserSession, owner: BrowserSession): boolean {
  return current.gameId === owner.gameId && current.generation === owner.generation;
}
