import { useShallow } from 'zustand/react/shallow';
import { useState, useCallback, useRef, useEffect, useMemo } from 'react';
import { useBrowserStore } from '@/entities/browser';
import { useDownloads } from '../hooks/useDownloads';
import { useBrowserLibrary } from '../hooks/useBrowserLibrary';
import { useBrowserBookmarkActions } from '../hooks/useBrowserBookmarkActions';
import { useBrowserWebviewEvents } from '../hooks/useBrowserWebviewEvents';
import { useBrowserSessionSync } from '../hooks/useBrowserSessionSync';
import { useBrowserTabActions } from '../hooks/useBrowserTabActions';
import { useWebviewSync } from '../hooks/useWebviewSync';
import { useGlobalBrowserOverlayActive } from '../hooks/useGlobalBrowserOverlayActive';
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
import { BrowserReturnBanner } from './BrowserReturnBanner';
import {
  BrowserNavigationErrorOverlay,
  BrowserOverlays,
  type ConfirmationRequest,
} from './BrowserOverlays';
import { Download } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { BrowserBookmark } from '@/shared/api/tauri/bindings';
import { useAppStore } from '@/app/store';
import { TopBarActionsPortal } from '@/widgets/top-bar';
import { hasActiveDownloadForTab } from '../downloadPresentation';
import {
  getBrowserSidePanelLayout,
  getBrowserSurfacePresentation,
  type BrowserSidePanel,
} from '../browserSurfacePresentation';
import { getChromeTrayAnchorOffset } from '../browserChromeTray';
import { findExistingDownloadStatus } from '../utils/browserUrl';

export function BrowserPage() {
  const { t } = useTranslation(['browser', 'layout']);
  const [urlInput, setUrlInput] = useState('');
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
  const hasNavigationError = navigationError?.label === activeTabId;
  const hasBlockingOverlay =
    isDownloadConfirmationOpen ||
    confirmation !== null ||
    editingBookmark !== null ||
    previewImageUrl !== null ||
    decodedText !== null;
  const isFindBarOpen = chromeTray.kind === 'find';
  const isFloatingChromeOpen = chromeTray.kind !== 'none' && chromeTray.kind !== 'find';

  const activeGameId = useAppStore((state) => state.activeGameId);
  const browserReturnContext = useAppStore((state) => state.browserReturnContext ?? null);
  const returnFromBrowser = useAppStore((state) => state.returnFromBrowser);
  const clearBrowserReturnContext = useAppStore((state) => state.clearBrowserReturnContext);
  const isAppMenuOpen = useAppStore((state) => state.isAppMenuOpen);
  const hasGlobalOverlay = useGlobalBrowserOverlayActive();
  const browserSurfacePresentation = useMemo(
    () =>
      getBrowserSurfacePresentation({
        activeSidePanel,
        availableWidth: browserContentWidth,
        hasBlockingOverlay,
        hasGlobalOverlay,
        hasNavigationError,
        isAppMenuOpen,
        isFindBarOpen,
        isFloatingChromeOpen,
      }),
    [
      activeSidePanel,
      browserContentWidth,
      hasBlockingOverlay,
      hasGlobalOverlay,
      hasNavigationError,
      isAppMenuOpen,
      isFindBarOpen,
      isFloatingChromeOpen,
    ],
  );

  const {
    downloads = [],
    activeCount,
    queuedCount,
  } = useDownloads(activeGameId, {
    subscribe: false,
    showFeedback: false,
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

  const {
    adblockEnabled,
    setAdblockEnabled,
    homepageUrl,
    handleToggleBookmark,
    handleDeleteBookmark,
    handleClearHistory,
    handleUpdateBookmark,
  } = useBrowserBookmarkActions({
    activeGameId,
    activeTab,
    activeBookmark,
    library: { addBookmark, deleteBookmark, updateBookmark, clearHistory },
    requestConfirmation,
    t,
  });

  const applyPendingBrowserNavigation = useCallback((label: string) => {
    const pending = takePendingBrowserNavigation(pendingBrowserNavigationRef.current, label);
    if (!pending) return;
    useBrowserStore.getState().updateTab(label, pending);
  }, []);

  useEffect(() => {
    setUrlInput(activeTab ? activeTab.url : '');
  }, [activeTab]);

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

  const syncState = useWebviewSync(containerRef, tabs, activeTabId, browserSurfacePresentation);
  const snapshotUrl = syncState?.snapshotUrl ?? null;
  const snapshotTabId = syncState?.snapshotTabId ?? null;
  const showFreezeSnapshot =
    Boolean(snapshotUrl) &&
    Boolean(activeTab && !activeTab.isNewTab) &&
    (snapshotTabId === activeTabId || chromeTray.kind === 'tab-context-menu');
  const activeTabIdRef = useRef(activeTabId);
  const onOpenNewWindowTabRef = useRef<(url: string) => void>(() => undefined);
  useEffect(() => {
    activeTabIdRef.current = activeTabId;
  }, [activeTabId]);

  useBrowserWebviewEvents({
    activeTabIdRef,
    pendingBrowserNavigationRef,
    setNavigationError,
    setPreviewImageUrl,
    setDecodedText,
    onOpenNewWindowTabRef,
    t,
  });

  const actions = useBrowserTabActions({
    tabs,
    activeTabId,
    activeTab,
    downloads,
    recentlyClosedTabs,
    findQuery,
    adblockEnabled,
    setAdblockEnabled,
    setUrlInput,
    setChromeTray,
    setNavigationError,
    requestConfirmation,
    setActiveTab,
    addTab,
    removeTab,
    recordClosedTab,
    removeLastClosedTab,
    applyPendingBrowserNavigation,
    t,
  });

  useEffect(() => {
    onOpenNewWindowTabRef.current = (url: string) => void actions.handleNavigate(url, true);
  }, [actions]);

  const existingPageDownloadStatus = useMemo(
    () =>
      activeTab && !activeTab.isNewTab
        ? findExistingDownloadStatus(activeTab.url, downloads)
        : null,
    [activeTab, downloads],
  );

  const closeChromeTray = useCallback(
    (restoreFocus: boolean = true) => {
      if (chromeTray.kind === 'none') return;
      const triggerId =
        chromeTray.kind === 'toolbar-menu'
          ? 'browser-toolbar-menu-trigger'
          : chromeTray.kind === 'site-info'
            ? 'browser-site-info-trigger'
            : chromeTray.kind === 'find'
              ? 'browser-url-input'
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
      if (
        event.key !== 'Escape' ||
        event.defaultPrevented ||
        document.querySelector('dialog[open], [aria-modal="true"]')
      ) {
        return;
      }
      event.preventDefault();
      closeChromeTray();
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

  const handleReturnToDiscover = useCallback(() => {
    if (
      browserReturnContext?.reason === 'gb-auth' &&
      browserReturnContext.tabId &&
      tabs.some((tab) => tab.id === browserReturnContext.tabId) &&
      !hasActiveDownloadForTab(downloads, browserReturnContext.tabId)
    ) {
      void actions.handleCloseTab(browserReturnContext.tabId);
    }
    if (returnFromBrowser) {
      returnFromBrowser();
    } else {
      useAppStore.getState().setWorkspaceView('discover');
    }
  }, [actions, browserReturnContext, downloads, returnFromBrowser, tabs]);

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

      <div className="relative shrink-0">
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
          isSiteInfoOpen={chromeTray.kind === 'site-info'}
          onSiteInfoOpenChange={(isOpen) =>
            setChromeTray(isOpen ? { kind: 'site-info' } : { kind: 'none' })
          }
          existingPageDownloadStatus={existingPageDownloadStatus}
          onOpenDownloads={handleOpenDownloads}
          onGoBack={actions.handleGoBack}
          onGoForward={actions.handleGoForward}
          onReload={actions.handleReload}
          onGoHome={() => {
            if (homepageUrl) void actions.handleNavigate(homepageUrl);
          }}
          hasHomepage={Boolean(homepageUrl)}
          onToggleBookmark={handleToggleBookmark}
        />
        {(actions.isNavigating || activeTab?.isLoading) && (
          <div
            aria-hidden="true"
            className="pointer-events-none absolute inset-x-0 bottom-0 z-20 h-0.5 bg-primary/85 animate-pulse"
          />
        )}
      </div>

      {isFindBarOpen && (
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
      )}

      {browserReturnContext?.view === 'discover' && (
        <BrowserReturnBanner
          reason={browserReturnContext.reason}
          onReturn={handleReturnToDiscover}
          onDismiss={clearBrowserReturnContext}
        />
      )}

      <div
        ref={browserContentRef}
        className="relative flex min-h-0 flex-1 overflow-hidden bg-base-100"
      >
        {sidePanelLayout === 'full' && sidePanel ? (
          <div className="min-h-0 flex-1">{sidePanel}</div>
        ) : (
          <>
            <div className="min-w-0 flex-1">
              <div ref={containerRef} className="relative h-full w-full bg-base-100">
                {showFreezeSnapshot && snapshotUrl && (
                  <img
                    src={snapshotUrl}
                    alt=""
                    aria-hidden="true"
                    draggable={false}
                    className="pointer-events-none absolute inset-0 h-full w-full select-none object-contain object-left-top"
                  />
                )}
                {hasNavigationError && navigationError && (
                  <BrowserNavigationErrorOverlay
                    url={navigationError.url}
                    onRetry={actions.handleReload}
                    onOpenExternally={actions.handleOpenExternally}
                  />
                )}
                {(!activeTab || activeTab.isNewTab) && (
                  <BrowserNewTabPage
                    bookmarks={bookmarks}
                    homepageUrl={homepageUrl}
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

        {isFloatingChromeOpen && (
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
