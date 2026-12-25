import { useEffect, useMemo, useRef, useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { Webview } from '@tauri-apps/api/webview';
import type { TFunction } from 'i18next';
import { createNewBrowserTab, useBrowserStore, type BrowserTab } from '@/entities/browser';
import { useAppStore } from '@/app/store';
import { commands } from '@/shared/api/tauri/bindings';
import { toast } from '@/shared/ui/toast';
import { getActiveDownloadIdsForTab } from '../downloadPresentation';
import type { BrowserDownloadItem } from '../types';
import { openBrowserTabForSession } from '../utils/openBrowserTab';
import { downloadsQueryKey } from './useDownloads';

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
  const queryClient = useQueryClient();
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

    setGameContext(activeGameId);
    setIsRestoringSession(true);
    const requestId = ++sessionRestoreRequest.current;
    let cancelled = false;

    if (currentBrowserState.gameId && currentBrowserState.gameId !== activeGameId) {
      const previousGameId = currentBrowserState.gameId;
      const sessionTabs = currentBrowserState.tabs.filter((tab) => !tab.isNewTab).slice(-12);
      const outgoingDownloads = queryClient.getQueryData?.<BrowserDownloadItem[]>(
        downloadsQueryKey(previousGameId),
      );
      void commands
        .browserSaveSessionTabs(
          previousGameId,
          sessionTabs.map((tab, position) => ({
            position,
            url: tab.url,
            title: tab.title,
            active: tab.id === currentBrowserState.activeTabId,
          })),
        )
        .catch((error) =>
          console.error('Failed to save Discover session before game switch:', error),
        );
      let keptHiddenForDownload = false;
      const isActiveSwitch = () =>
        requestId === sessionRestoreRequest.current &&
        useAppStore.getState().activeGameId === activeGameId;
      const closeOrHideTabs = currentBrowserState.tabs
        .filter((tab) => !tab.isNewTab)
        .map(async (tab) => {
          const activeIds = getActiveDownloadIdsForTab(outgoingDownloads, tab.id);
          const webview = await Webview.getByLabel(tab.id);
          if (!isActiveSwitch()) {
            return;
          }
          if (activeIds.length > 0) {
            keptHiddenForDownload = true;
            useBrowserStore.getState().markHiddenActiveDownloadTab(tab.id, activeIds);
            await webview?.hide();
            return;
          }
          await webview?.close();
        });
      void Promise.all(closeOrHideTabs)
        .then(() => {
          if (isActiveSwitch() && keptHiddenForDownload) {
            toast.info(t('tabs.active_download_kept_alive'));
          }
        })
        .catch((error) => {
          console.warn('Failed to close or hide browser tabs on game switch:', error);
        });
    }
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
        let restoredActiveLabel: string | null = null;
        for (const savedTab of savedTabs) {
          if (cancelled) return;
          const label = await openBrowserTabForSession({
            url: savedTab.url,
            title: savedTab.title || t('tabs.loading'),
          });
          if (cancelled) return;
          if (!label) continue;
          applyPendingBrowserNavigation(label);
          if (savedTab.active) restoredActiveLabel = label;
        }
        if (!cancelled && restoredActiveLabel) {
          setActiveTab(restoredActiveLabel);
        }
        if (!cancelled && useBrowserStore.getState().tabs.length === 0) {
          addTab(createNewBrowserTab());
        }
      })
      .catch((error) => {
        console.error('Failed to restore Discover tabs:', error);
        if (!cancelled && useBrowserStore.getState().tabs.length === 0) {
          addTab(createNewBrowserTab());
        }
      })
      .finally(() => {
        if (!cancelled && requestId === sessionRestoreRequest.current) {
          setIsRestoringSession(false);
        }
      });

    return () => {
      cancelled = true;
    };
  }, [
    activeGameId,
    addTab,
    applyPendingBrowserNavigation,
    queryClient,
    setActiveTab,
    setGameContext,
    t,
  ]);

  const serializedSessionTabs = useMemo(
    () =>
      JSON.stringify(
        tabs
          .filter((tab) => !tab.isNewTab)
          .slice(-12)
          .map((tab, position) => ({
            position,
            url: tab.url,
            title: tab.title,
            active: tab.id === activeTabId,
          })),
      ),
    [activeTabId, tabs],
  );

  useEffect(() => {
    if (isRestoringSession || !activeGameId) return;
    const payload = JSON.parse(serializedSessionTabs) as Array<{
      position: number;
      url: string;
      title: string;
      active: boolean;
    }>;
    const timer = window.setTimeout(() => {
      void commands.browserSaveSessionTabs(activeGameId, payload).catch((error) => {
        console.error('Failed to save Discover session:', error);
        toast.warning(t('tabs.session_save_failed'));
      });
    }, 400);
    return () => window.clearTimeout(timer);
  }, [activeGameId, isRestoringSession, serializedSessionTabs, t]);
}
