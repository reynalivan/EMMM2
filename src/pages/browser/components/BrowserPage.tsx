import { useShallow } from 'zustand/react/shallow';
import { useState, useCallback, useRef, useEffect, useMemo } from 'react';
import { useBrowserStore } from '@/entities/browser';
import { useDownloads } from '../hooks/useDownloads';
import { useBrowserLibrary } from '../hooks/useBrowserLibrary';
import { useBrowserWebviewEvents } from '../hooks/useBrowserWebviewEvents';
import { useBrowserSessionSync } from '../hooks/useBrowserSessionSync';
import { useBrowserTabActions } from '../hooks/useBrowserTabActions';
import { useWebviewSync } from '../hooks/useWebviewSync';
import {
  takePendingBrowserNavigation,
  type BrowserNavigationUpdate,
} from '../utils/browserNavigation';
import { BrowserTabBar } from './BrowserTabBar';
import { BrowserToolbar } from './BrowserToolbar';
import { DownloadManagerPanel } from './DownloadManagerPanel';
import { BrowserLibraryPanel } from './BrowserLibraryPanel';
import { BrowserNewTabPage } from './BrowserNewTabPage';
import { BrowserChromeTrayPanel, type BrowserChromeTray } from './BrowserChromeTrayPanel';
import {
  BrowserNavigationErrorOverlay,
  BrowserOverlays,
  type ConfirmationRequest,
} from './BrowserOverlays';
import { Download } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { commands, type BrowserBookmark } from '@/shared/api/tauri/bindings';
import { toast } from '@/shared/ui/toast';
import { useAppStore } from '@/app/store';
import { useHotkeyNoticeStore } from '@/features/hotkey-feedback';
import { TopBarActionsPortal } from '@/widgets/top-bar';
import {
  getBrowserSidePanelLayout,
  getBrowserSurfacePresentation,
  type BrowserSidePanel,
} from '../browserSurfacePresentation';
import { getChromeTrayAnchorOffset } from '../browserChromeTray';

export function BrowserPage() {
  const { t } = useTranslation(['browser', 'layout']);
  const [urlInput, setUrlInput] = useState('');
  const [adblockEnabled, setAdblockEnabled] = useState(true);
  const [isLibraryOpen, setIsLibraryOpen] = useState(false);
  const [navigationError, setNavigationError] = useState<{
    label: string;
    url: string;
    status: number;
  } | null>(null);
  const [findQuery, setFindQuery] = useState('');
  const [confirmation, setConfirmation] = useState<ConfirmationRequest | null>(null);
  const [chromeTray, setChromeTray] = useState<BrowserChromeTray>({ kind: 'none' });
  const [libraryTab, setLibraryTab] = useState<'bookmarks' | 'history'>('bookmarks');
  const [editingBookmark, setEditingBookmark] = useState<BrowserBookmark | null>(null);
  const [previewImageUrl, setPreviewImageUrl] = useState<string | null>(null);
  const [decodedText, setDecodedText] = useState<string | null>(null);
  const pendingBrowserNavigationRef = useRef(new Map<string, BrowserNavigationUpdate>());

  const browserPageRef = useRef<HTMLDivElement>(null);
  const containerRef = useRef<HTMLDivElement>(null);
  const browserContentRef = useRef<HTMLDivElement>(null);
  const [browserContentWidth, setBrowserContentWidth] = useState(0);

  const {
    openDownloadPanel,
    closeDownloadPanel,
    isDownloadPanelOpen,
    isDownloadConfirmationOpen,
    tabs,
    activeTabId,
    recentlyClosedTabs,
    addTab,
    removeTab,
    recordClosedTab,
    removeLastClosedTab,
    setActiveTab,
    setGameContext,
  } = useBrowserStore(
    useShallow((state) => ({
      openDownloadPanel: state.openDownloadPanel,
      closeDownloadPanel: state.closeDownloadPanel,
      isDownloadPanelOpen: state.isDownloadPanelOpen,
      isDownloadConfirmationOpen: state.isDownloadConfirmationOpen,
      tabs: state.tabs,
      activeTabId: state.activeTabId,
      recentlyClosedTabs: state.recentlyClosedTabs,
      addTab: state.addTab,
      removeTab: state.removeTab,
      recordClosedTab: state.recordClosedTab,
      removeLastClosedTab: state.removeLastClosedTab,
      setActiveTab: state.setActiveTab,
      setGameContext: state.setGameContext,
    })),
  );

  const activeSidePanel: BrowserSidePanel = isDownloadPanelOpen
    ? 'downloads'
    : isLibraryOpen
      ? 'library'
      : null;
  const sidePanelLayout = getBrowserSidePanelLayout(activeSidePanel, browserContentWidth);
  const hasBlockingOverlay =
    isDownloadConfirmationOpen ||
    confirmation !== null ||
    editingBookmark !== null ||
    previewImageUrl !== null ||
    decodedText !== null ||
    navigationError?.label === activeTabId;

  const activeGameId = useAppStore((state) => state.activeGameId);
  const isAppMenuOpen = useAppStore((state) => state.isAppMenuOpen);
  const hasHotkeyNotice = useHotkeyNoticeStore((state) => state.notice !== null);
  const browserSurfacePresentation = useMemo(
    () =>
      getBrowserSurfacePresentation({
        activeSidePanel,
        availableWidth: browserContentWidth,
        hasBlockingOverlay,
        hasHotkeyNotice,
        isAppMenuOpen,
        isChromeTrayOpen: chromeTray.kind !== 'none',
      }),
    [
      activeSidePanel,
      browserContentWidth,
      chromeTray.kind,
      hasBlockingOverlay,
      hasHotkeyNotice,
      isAppMenuOpen,
    ],
  );

  const { activeCount, queuedCount } = useDownloads(activeGameId, {
    showFeedback: true,
    onOpenDownloads: openDownloadPanel,
  });
  const pendingDownloadCount = activeCount + queuedCount;
  const {
    bookmarks,
    history,
    privacySummary,
    isLoading: isLibraryLoading,
    addBookmark,
    deleteBookmark,
    updateBookmark,
    clearHistory,
  } = useBrowserLibrary();

  useEffect(() => {
    if (isDownloadPanelOpen) {
      setIsLibraryOpen(false);
    }
  }, [isDownloadPanelOpen]);

  const activeTab = tabs.find((t) => t.id === activeTabId);
  const activeBookmark = activeTab
    ? bookmarks.find((bookmark) => bookmark.url === activeTab.url)
    : undefined;

  const requestConfirmation = useCallback(
    (message: string, onConfirm: ConfirmationRequest['onConfirm']) => {
      setConfirmation({ message, onConfirm });
    },
    [],
  );

  const applyPendingBrowserNavigation = useCallback((label: string) => {
    const pending = takePendingBrowserNavigation(pendingBrowserNavigationRef.current, label);
    if (!pending) return;
    useBrowserStore.getState().updateTab(label, pending);
  }, []);

  useEffect(() => {
    setUrlInput(activeTab ? activeTab.url : '');
  }, [activeTab]);

  useEffect(() => {
    commands
      .browserGetAdblockEnabled()
      .then(setAdblockEnabled)
      .catch((error) => console.error('Failed to load Discover ad-block setting:', error));
  }, []);

  useBrowserSessionSync({
    activeGameId,
    tabs,
    activeTabId,
    addTab,
    setActiveTab,
    setGameContext,
    applyPendingBrowserNavigation,
    t,
  });

  useEffect(() => {
    const content = browserContentRef.current;
    if (!content) return;
    const updateWidth = () => setBrowserContentWidth(content.getBoundingClientRect().width);
    updateWidth();
    const observer = new ResizeObserver(updateWidth);
    observer.observe(content);
    return () => observer.disconnect();
  }, []);

  useWebviewSync(containerRef, tabs, activeTabId, browserSurfacePresentation);
  const activeTabIdRef = useRef(activeTabId);
  useEffect(() => {
    activeTabIdRef.current = activeTabId;
  }, [activeTabId]);

  useBrowserWebviewEvents({
    activeTabIdRef,
    pendingBrowserNavigationRef,
    setNavigationError,
    setPreviewImageUrl,
    setDecodedText,
    t,
  });

  const actions = useBrowserTabActions({
    tabs,
    activeTabId,
    activeTab,
    recentlyClosedTabs,
    findQuery,
    adblockEnabled,
    setAdblockEnabled,
    setUrlInput,
    setChromeTray,
    setNavigationError,
    requestConfirmation,
    addTab,
    removeTab,
    recordClosedTab,
    removeLastClosedTab,
    applyPendingBrowserNavigation,
    t,
  });

  const handleToggleBookmark = async () => {
    if (!activeTab || activeTab.isNewTab) return;
    try {
      if (activeBookmark) {
        await deleteBookmark.mutateAsync(activeBookmark.id);
      } else {
        await addBookmark.mutateAsync({
          url: activeTab.url,
          title: activeTab.title,
          favicon: activeTab.favicon ?? null,
        });
      }
    } catch (error) {
      console.error('Failed to update Discover bookmark:', error);
      toast.error(t('tabs.operation_failed'));
    }
  };

  const handleDeleteBookmark = async (id: string) => {
    try {
      await deleteBookmark.mutateAsync(id);
    } catch (error) {
      console.error('Failed to delete Discover bookmark:', error);
      toast.error(t('tabs.operation_failed'));
    }
  };

  const handleClearHistory = async () => {
    requestConfirmation(t('library.clear_history_confirm'), async () => {
      try {
        await clearHistory.mutateAsync();
        toast.success(t('library.history_cleared'));
      } catch (error) {
        console.error('Failed to clear Discover history:', error);
        toast.error(t('tabs.operation_failed'));
      }
    });
  };

  const handleUpdateBookmark = async (input: {
    id: string;
    url: string;
    title: string;
  }): Promise<boolean> => {
    try {
      await updateBookmark.mutateAsync(input);
      return true;
    } catch (error) {
      console.error('Failed to update Discover bookmark:', error);
      toast.error(t('tabs.operation_failed'));
      return false;
    }
  };

  const closeChromeTray = useCallback(
    (restoreFocus: boolean = true) => {
      if (chromeTray.kind === 'none') return;
      const triggerId =
        chromeTray.kind === 'toolbar-menu'
          ? 'browser-toolbar-menu-trigger'
          : chromeTray.kind === 'tab-context-menu'
            ? `browser-tab-trigger-${chromeTray.tab.id}`
            : null;
      if (restoreFocus && triggerId) {
        document.getElementById(triggerId)?.focus();
      }
      setChromeTray({ kind: 'none' });
    },
    [chromeTray],
  );

  useEffect(() => {
    if (chromeTray.kind === 'none') return;
    const closeOnEscape = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault();
        closeChromeTray();
      }
    };
    window.addEventListener('keydown', closeOnEscape);
    return () => window.removeEventListener('keydown', closeOnEscape);
  }, [chromeTray.kind, closeChromeTray]);

  const handleUrlSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    const url = urlInput.trim();
    if (url) {
      void actions.handleNavigate(url);
    }
  };

  const handleBrowserMenuOpenChange = useCallback(
    (isOpen: boolean) => {
      if (isOpen) {
        setChromeTray({ kind: 'toolbar-menu' });
        return;
      }
      closeChromeTray();
    },
    [closeChromeTray],
  );

  const handleOpenDownloads = useCallback(() => {
    setIsLibraryOpen(false);
    openDownloadPanel();
  }, [openDownloadPanel]);

  const handleOpenLibrary = useCallback(
    (tab: 'bookmarks' | 'history') => {
      closeDownloadPanel();
      setLibraryTab(tab);
      setIsLibraryOpen(true);
    },
    [closeDownloadPanel],
  );

  const sidePanel =
    activeSidePanel === 'downloads' ? (
      <DownloadManagerPanel layout={sidePanelLayout} />
    ) : activeSidePanel === 'library' ? (
      <BrowserLibraryPanel
        layout={sidePanelLayout}
        bookmarks={bookmarks}
        history={history}
        privacy={privacySummary}
        isLoading={isLibraryLoading}
        activeTab={libraryTab}
        onTabChange={setLibraryTab}
        onClose={() => setIsLibraryOpen(false)}
        onNavigate={(url) => {
          setIsLibraryOpen(false);
          void actions.handleNavigate(url);
        }}
        onDeleteBookmark={handleDeleteBookmark}
        onEditBookmark={setEditingBookmark}
        onClearHistory={handleClearHistory}
      />
    ) : null;

  return (
    <div
      ref={browserPageRef}
      className="flex flex-col h-full relative overflow-hidden bg-base-100/85"
    >
      <TopBarActionsPortal>
        <button
          type="button"
          className="btn btn-ghost btn-sm btn-square relative"
          onClick={handleOpenDownloads}
          title={t('tabs.open_downloads')}
          aria-label={t('tabs.open_downloads')}
        >
          <Download size={18} />
          {pendingDownloadCount > 0 && (
            <span className="badge badge-primary badge-xs absolute -right-1 -top-1">
              {pendingDownloadCount}
            </span>
          )}
        </button>
      </TopBarActionsPortal>
      <BrowserTabBar
        tabs={tabs}
        activeTabId={activeTabId}
        onSelectTab={(id) => {
          setActiveTab(id);
          setChromeTray({ kind: 'none' });
        }}
        onCloseTab={(id) => void actions.handleCloseTab(id)}
        onNewTab={actions.handleNewTab}
        onOpenContextMenu={(tab, clientX) => {
          const surface = browserPageRef.current?.getBoundingClientRect();
          setChromeTray({
            kind: 'tab-context-menu',
            tab,
            anchorLeftPx: getChromeTrayAnchorOffset({
              clientX,
              surfaceLeft: surface?.left ?? 0,
              surfaceWidth: surface?.width ?? 0,
            }),
          });
        }}
      />

      <BrowserToolbar
        urlInput={urlInput}
        onUrlInputChange={setUrlInput}
        onUrlSubmit={handleUrlSubmit}
        activeTabId={activeTabId}
        activeTabUrl={activeTab?.isNewTab ? null : (activeTab?.url ?? null)}
        isNewTab={Boolean(activeTab?.isNewTab)}
        isBookmarked={Boolean(activeBookmark)}
        isNavigating={actions.isNavigating || Boolean(activeTab?.isLoading)}
        isRefreshing={actions.isRefreshing}
        isMoreMenuOpen={chromeTray.kind === 'toolbar-menu'}
        onMoreMenuOpenChange={handleBrowserMenuOpenChange}
        onGoBack={actions.handleGoBack}
        onGoForward={actions.handleGoForward}
        onReload={actions.handleReload}
        onToggleBookmark={handleToggleBookmark}
      />

      <BrowserChromeTrayPanel
        chromeTray={chromeTray}
        findQuery={findQuery}
        onFindQueryChange={setFindQuery}
        onFindSubmit={actions.handleFind}
        onCloseTray={() => closeChromeTray()}
        activeTabId={activeTabId}
        activeTab={activeTab}
        adblockEnabled={adblockEnabled}
        canRestoreLastClosedTab={recentlyClosedTabs.length > 0}
        onChangeZoom={actions.handleChangeZoom}
        onClearCache={actions.handleClearCache}
        onClearCookiesAndSiteData={actions.handleClearCookiesAndSiteData}
        onNewTab={actions.handleNewTab}
        onOpenExternally={actions.handleOpenExternally}
        onOpenFind={() => setChromeTray({ kind: 'find' })}
        onOpenLibrary={handleOpenLibrary}
        onToggleAdblock={actions.handleToggleAdblock}
        onCloseTab={actions.handleCloseTab}
        onDuplicateTab={actions.handleDuplicateTab}
        onReloadTab={actions.handleReloadTab}
        onRestoreLastClosedTab={actions.handleRestoreLastClosedTab}
      />

      <div
        ref={browserContentRef}
        className="relative flex min-h-0 flex-1 overflow-hidden bg-base-100"
      >
        {sidePanelLayout === 'full' && sidePanel ? (
          <div className="min-h-0 flex-1">{sidePanel}</div>
        ) : (
          <>
            <div
              className="min-w-0 flex-1"
              style={
                browserSurfacePresentation.leftInsetPx > 0
                  ? { marginLeft: browserSurfacePresentation.leftInsetPx }
                  : undefined
              }
            >
              <div ref={containerRef} className="relative h-full w-full bg-base-100">
                {navigationError?.label === activeTabId && (
                  <BrowserNavigationErrorOverlay
                    url={navigationError.url}
                    onRetry={actions.handleReload}
                    onOpenExternally={actions.handleOpenExternally}
                  />
                )}
                {(!activeTab || activeTab.isNewTab) && (
                  <BrowserNewTabPage
                    bookmarks={bookmarks}
                    onNavigate={(url) => void actions.handleNavigate(url)}
                    onSearchGoogle={actions.handleSearchGoogle}
                    onEditBookmark={setEditingBookmark}
                    onOpenBookmarks={() => handleOpenLibrary('bookmarks')}
                  />
                )}
              </div>
            </div>
            {sidePanelLayout === 'docked' && sidePanel}
          </>
        )}
      </div>

      <BrowserOverlays
        editingBookmark={editingBookmark}
        isSavingBookmark={updateBookmark.isPending}
        onCloseBookmarkEditor={() => setEditingBookmark(null)}
        onSaveBookmark={handleUpdateBookmark}
        previewImageUrl={previewImageUrl}
        onCloseImagePreview={() => setPreviewImageUrl(null)}
        decodedText={decodedText}
        onOpenDecodedLink={(url) => {
          setDecodedText(null);
          void actions.handleNavigate(url, true);
        }}
        onCloseDecodedText={() => setDecodedText(null)}
        confirmation={confirmation}
        onCancelConfirmation={() => setConfirmation(null)}
        onConfirmAction={() => {
          const action = confirmation?.onConfirm;
          setConfirmation(null);
          void action?.();
        }}
      />
    </div>
  );
}
