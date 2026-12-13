import { useEffect, useRef, useState } from 'react';
import { Webview } from '@tauri-apps/api/webview';
import type { TFunction } from 'i18next';
import { createNewBrowserTab, useBrowserStore, type BrowserTab } from '@/entities/browser';
import { useAppStore } from '@/app/store';
import { commands } from '@/shared/api/tauri/bindings';
import { toast } from '@/shared/ui/toast';
import { openBrowserTabForSession } from '../utils/openBrowserTab';

interface UseBrowserSessionSyncParams {
  activeGameId: string | null;
  tabs: BrowserTab[];
  activeTabId: string | null;
  addTab: (tab: BrowserTab) => void;
  setActiveTab: (id: string) => void;
  setGameContext: (gameId: string | null) => void;
  applyPendingBrowserNavigation: (label: string) => void;
  t: TFunction<['browser', 'layout']>;
}

export function useBrowserSessionSync({
  activeGameId,
  tabs,
  activeTabId,
  addTab,
  setActiveTab,
  setGameContext,
  applyPendingBrowserNavigation,
  t,
}: UseBrowserSessionSyncParams) {
  const [isRestoringSession, setIsRestoringSession] = useState(true);
  const sessionRestoreRequest = useRef(0);

  useEffect(() => {
    if (!activeGameId) {
      setGameContext(null);
      if (useBrowserStore.getState().tabs.length === 0) {
        addTab(createNewBrowserTab());
      }
      setIsRestoringSession(false);
      return;
    }

    const currentBrowserState = useBrowserStore.getState();
    if (currentBrowserState.gameId === activeGameId) {
      if (currentBrowserState.tabs.length === 0) {
        addTab(createNewBrowserTab());
      }
      setIsRestoringSession(false);
      return;
    }

    if (currentBrowserState.gameId && currentBrowserState.gameId !== activeGameId) {
      const sessionTabs = currentBrowserState.tabs.filter((tab) => !tab.isNewTab).slice(-12);
      void commands.browserSaveSessionTabs(
        currentBrowserState.gameId,
        sessionTabs.map((tab, position) => ({
          position,
          url: tab.url,
          title: tab.title,
          active: tab.id === currentBrowserState.activeTabId,
        })),
      );
      void Promise.all(
        currentBrowserState.tabs
          .filter((tab) => !tab.isNewTab)
          .map(async (tab) => {
            const webview = await Webview.getByLabel(tab.id);
            await webview?.close();
          }),
      ).catch(() => undefined);
    }

    setGameContext(activeGameId);
    setIsRestoringSession(true);
    const requestId = ++sessionRestoreRequest.current;
    let cancelled = false;
    commands
      .browserGetSessionTabs(activeGameId)
      .then(async (savedTabs) => {
        if (
          cancelled ||
          requestId !== sessionRestoreRequest.current ||
          useAppStore.getState().activeGameId !== activeGameId
        ) {
          return;
        }
        if (savedTabs.length === 0) {
          addTab(createNewBrowserTab());
          return;
        }
        for (const savedTab of savedTabs) {
          if (cancelled) return;
          const label = await openBrowserTabForSession({
            url: savedTab.url,
            title: savedTab.title || t('tabs.loading'),
          });
          if (cancelled || !label) return;
          applyPendingBrowserNavigation(label);
          if (savedTab.active) setActiveTab(label);
        }
      })
      .catch((error) => console.error('Failed to restore Discover tabs:', error))
      .finally(() => {
        if (!cancelled && requestId === sessionRestoreRequest.current) {
          setIsRestoringSession(false);
        }
      });

    return () => {
      cancelled = true;
    };
  }, [activeGameId, addTab, applyPendingBrowserNavigation, setActiveTab, setGameContext, t]);

  useEffect(() => {
    if (isRestoringSession || !activeGameId) return;
    const sessionTabs = tabs.filter((tab) => !tab.isNewTab).slice(-12);
    const timer = window.setTimeout(() => {
      void commands
        .browserSaveSessionTabs(
          activeGameId,
          sessionTabs.map((tab, position) => ({
            position,
            url: tab.url,
            title: tab.title,
            active: tab.id === activeTabId,
          })),
        )
        .catch((error) => {
          console.error('Failed to save Discover session:', error);
          toast.warning(t('tabs.session_save_failed'));
        });
    }, 400);
    return () => window.clearTimeout(timer);
  }, [activeGameId, activeTabId, isRestoringSession, t, tabs]);
}
