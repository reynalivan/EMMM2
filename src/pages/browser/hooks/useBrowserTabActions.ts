import { useCallback, useEffect, useState } from 'react';
import { Webview } from '@tauri-apps/api/webview';
import type { TFunction } from 'i18next';
import { createNewBrowserTab, useBrowserStore, type BrowserTab } from '@/entities/browser';
import { commands } from '@/shared/api/tauri/bindings';
import { toast } from '@/shared/ui/toast';
import type { BrowserChromeTray } from '../components/BrowserChromeTrayPanel';
import type { ConfirmationRequest } from '../components/BrowserOverlays';
import { normalizeBrowserUrl } from '../utils/browserUrl';
import { openBrowserTabForSession } from '../utils/openBrowserTab';

function navigationWarningKey(
  url: string,
): 'tabs.http_warning' | 'tabs.suspicious_url_warning' | null {
  try {
    const parsed = new URL(url);
    if (parsed.protocol === 'http:') return 'tabs.http_warning';
    if (
      parsed.username ||
      parsed.password ||
      parsed.hostname.includes('xn--') ||
      /^\d{1,3}(\.\d{1,3}){3}$/.test(parsed.hostname)
    ) {
      return 'tabs.suspicious_url_warning';
    }
  } catch {
    return 'tabs.suspicious_url_warning';
  }
  return null;
}

interface UseBrowserTabActionsParams {
  tabs: BrowserTab[];
  activeTabId: string | null;
  activeTab: BrowserTab | undefined;
  recentlyClosedTabs: ReadonlyArray<{ url: string; title: string }>;
  findQuery: string;
  adblockEnabled: boolean;
  setAdblockEnabled: (enabled: boolean) => void;
  setUrlInput: (value: string) => void;
  setChromeTray: (tray: BrowserChromeTray) => void;
  setNavigationError: (error: { label: string; url: string; status: number } | null) => void;
  requestConfirmation: (message: string, onConfirm: ConfirmationRequest['onConfirm']) => void;
  addTab: (tab: BrowserTab) => void;
  removeTab: (id: string) => void;
  recordClosedTab: (tab: BrowserTab) => void;
  removeLastClosedTab: () => void;
  applyPendingBrowserNavigation: (label: string) => void;
  t: TFunction<['browser', 'layout']>;
}

export function useBrowserTabActions({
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
}: UseBrowserTabActionsParams) {
  const [isNavigating, setIsNavigating] = useState(false);
  const [isRefreshing, setIsRefreshing] = useState(false);

  const performNavigate = useCallback(
    async (url: string, asNewTab: boolean = false) => {
      setChromeTray({ kind: 'none' });
      setNavigationError(null);
      setIsNavigating(true);
      try {
        const currentTab = tabs.find((tab) => tab.id === activeTabId);
        if (asNewTab || !currentTab || currentTab.isNewTab) {
          const label = await openBrowserTabForSession({
            title: t('tabs.loading'),
            url,
            replaceTabId: !asNewTab && currentTab?.isNewTab ? currentTab.id : undefined,
          });
          if (label) applyPendingBrowserNavigation(label);
        } else if (activeTabId) {
          await commands.browserNavigate(activeTabId, url);
          useBrowserStore.getState().updateTab(activeTabId, { url });
        }
      } catch (err) {
        console.error('Failed to navigate browser:', err);
        toast.error(t('tabs.operation_failed'));
      } finally {
        setIsNavigating(false);
      }
    },
    [activeTabId, applyPendingBrowserNavigation, setChromeTray, setNavigationError, t, tabs],
  );

  const handleNavigate = useCallback(
    async (url: string, asNewTab: boolean = false) => {
      const normalized = normalizeBrowserUrl(url);
      const warning = navigationWarningKey(normalized);
      if (warning) {
        requestConfirmation(t(warning), () => performNavigate(normalized, asNewTab));
        return;
      }
      await performNavigate(normalized, asNewTab);
    },
    [performNavigate, requestConfirmation, t],
  );

  const handleReloadTab = useCallback(
    async (id: string) => {
      const tab = tabs.find((candidate) => candidate.id === id);
      if (!tab || tab.isNewTab) return;
      setNavigationError(null);
      setIsRefreshing(true);
      try {
        await commands.browserReloadTab(id);
      } catch (err) {
        console.error('Failed to reload:', err);
        toast.error(t('tabs.operation_failed'));
      } finally {
        setIsRefreshing(false);
      }
    },
    [setNavigationError, t, tabs],
  );

  const handleReload = useCallback(() => {
    if (activeTabId) void handleReloadTab(activeTabId);
  }, [activeTabId, handleReloadTab]);

  const handleGoBack = async () => {
    if (!activeTabId || activeTab?.isNewTab) return;
    try {
      await commands.browserGoBack(activeTabId);
    } catch (err) {
      console.error('Failed to go back:', err);
      toast.error(t('tabs.operation_failed'));
    }
  };

  const handleGoForward = async () => {
    if (!activeTabId || activeTab?.isNewTab) return;
    try {
      await commands.browserGoForward(activeTabId);
    } catch (err) {
      console.error('Failed to go forward:', err);
      toast.error(t('tabs.operation_failed'));
    }
  };

  const handleNewTab = useCallback(() => {
    setChromeTray({ kind: 'none' });
    addTab(createNewBrowserTab());
    setUrlInput('');
  }, [addTab, setChromeTray, setUrlInput]);

  const handleDuplicateTab = useCallback(
    async (id: string) => {
      const sourceTab = tabs.find((tab) => tab.id === id);
      if (!sourceTab || sourceTab.isNewTab || !sourceTab.url) {
        handleNewTab();
        return;
      }
      try {
        const label = await openBrowserTabForSession({
          title: sourceTab.title || t('tabs.loading'),
          url: sourceTab.url,
        });
        if (label) applyPendingBrowserNavigation(label);
      } catch (error) {
        console.error('Failed to duplicate Discover tab:', error);
        toast.error(t('tabs.operation_failed'));
      }
    },
    [applyPendingBrowserNavigation, handleNewTab, t, tabs],
  );

  const handleRestoreLastClosedTab = useCallback(async () => {
    const lastClosedTab = recentlyClosedTabs[0];
    if (!lastClosedTab?.url) return;
    try {
      const label = await openBrowserTabForSession({
        title: lastClosedTab.title || t('tabs.loading'),
        url: lastClosedTab.url,
      });
      if (label) {
        applyPendingBrowserNavigation(label);
        removeLastClosedTab();
      }
    } catch (error) {
      console.error('Failed to restore Discover tab:', error);
      toast.error(t('tabs.operation_failed'));
    }
  }, [applyPendingBrowserNavigation, recentlyClosedTabs, removeLastClosedTab, t]);

  const handleToggleAdblock = async () => {
    const nextEnabled = !adblockEnabled;
    try {
      await commands.browserSetAdblockEnabled(nextEnabled);
      setAdblockEnabled(nextEnabled);
      await handleReload();
      toast.success(t(nextEnabled ? 'tabs.adblock_enabled' : 'tabs.adblock_disabled'));
    } catch (error) {
      console.error('Failed to update Discover ad-block setting:', error);
      toast.error(t('tabs.operation_failed'));
    }
  };

  const handleClearCookiesAndSiteData = async () => {
    if (!activeTabId || activeTab?.isNewTab) return;
    requestConfirmation(t('tabs.clear_cookies_and_site_data_confirm'), async () => {
      try {
        await commands.browserClearCookiesAndSiteData(activeTabId);
        toast.success(t('tabs.cookies_and_site_data_cleared'));
      } catch (err) {
        console.error('Failed to clear Discover cookies and site data:', err);
        toast.error(t('tabs.operation_failed'));
      }
    });
  };

  const handleClearCache = async () => {
    if (!activeTabId || activeTab?.isNewTab) return;
    requestConfirmation(t('tabs.clear_cache_confirm'), async () => {
      try {
        await commands.browserClearCache(activeTabId);
        toast.success(t('tabs.cache_cleared'));
      } catch (err) {
        console.error('Failed to clear Discover cache:', err);
        toast.error(t('tabs.operation_failed'));
      }
    });
  };

  const handleOpenExternally = async () => {
    if (!activeTab || activeTab.isNewTab) return;
    try {
      await commands.browserOpenExternally(activeTab.url);
    } catch (error) {
      console.error('Failed to open external browser:', error);
      toast.error(t('tabs.operation_failed'));
    }
  };

  const handleChangeZoom = async (zoom: number) => {
    if (!activeTabId || activeTab?.isNewTab) return;
    try {
      await commands.browserSetZoom(activeTabId, zoom);
      useBrowserStore.getState().updateTab(activeTabId, { zoom });
    } catch (error) {
      console.error('Failed to change Discover zoom:', error);
      toast.error(t('tabs.operation_failed'));
    }
  };

  const handleFind = async () => {
    if (!activeTabId || activeTab?.isNewTab || !findQuery.trim()) return;
    try {
      await commands.browserFindInPage(activeTabId, findQuery.trim());
      setChromeTray({ kind: 'none' });
    } catch (error) {
      console.error('Failed to find text in Discover tab:', error);
      toast.error(t('tabs.operation_failed'));
    }
  };

  const handleCloseTab = useCallback(
    async (id: string) => {
      const tab = tabs.find((candidate) => candidate.id === id);
      if (!tab?.isNewTab) {
        try {
          const webview = await Webview.getByLabel(id);
          if (webview) await webview.close();
        } catch (error) {
          console.debug('[Browser] Webview was already closed:', error);
        }
      }
      if (tab) recordClosedTab(tab);
      removeTab(id);
    },
    [recordClosedTab, removeTab, tabs],
  );

  const handleSearchGoogle = useCallback(
    (query: string) => {
      void handleNavigate(`https://www.google.com/search?q=${encodeURIComponent(query)}`);
    },
    [handleNavigate],
  );

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (!(event.ctrlKey || event.metaKey)) return;
      const lower = event.key.toLowerCase();
      if (lower === 'f' && activeTabId && !activeTab?.isNewTab) {
        event.preventDefault();
        setChromeTray({ kind: 'find' });
      }
      if (lower === 'l') {
        event.preventDefault();
        document.getElementById('browser-url-input')?.focus();
      }
      if (lower === 't') {
        event.preventDefault();
        void handleNewTab();
      }
      if (lower === 'r' && activeTabId && !activeTab?.isNewTab) {
        event.preventDefault();
        void handleReload();
      }
      if (lower === 'w' && activeTabId) {
        event.preventDefault();
        void handleCloseTab(activeTabId);
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [activeTab?.isNewTab, activeTabId, handleCloseTab, handleNewTab, handleReload, setChromeTray]);

  return {
    isNavigating,
    isRefreshing,
    handleNavigate,
    handleReloadTab,
    handleReload,
    handleGoBack,
    handleGoForward,
    handleNewTab,
    handleDuplicateTab,
    handleRestoreLastClosedTab,
    handleToggleAdblock,
    handleClearCookiesAndSiteData,
    handleClearCache,
    handleOpenExternally,
    handleChangeZoom,
    handleFind,
    handleCloseTab,
    handleSearchGoogle,
  };
}
