import { useEffect, useRef, useState, type RefObject } from 'react';
import { Webview } from '@tauri-apps/api/webview';
import { LogicalPosition, LogicalSize } from '@tauri-apps/api/dpi';
import type { BrowserTab } from '@/entities/browser';
import { commands } from '@/shared/api/tauri/bindings';
import { isDemoMode } from '@/shared/lib/appMode';
import type { BrowserSurfacePresentation } from '../browserSurfacePresentation';

export interface WebviewSyncState {
  snapshotUrl: string | null;
  snapshotTabId: string | null;
}

function waitForNextPaint(): Promise<void> {
  return new Promise((resolve) => {
    window.requestAnimationFrame(() => {
      window.requestAnimationFrame(() => resolve());
    });
  });
}

let activeSyncMountId = 0;

/**
 * Keeps the native Tauri webviews positioned over `containerRef`, showing only
 * the active tab. When an overlay needs to render above the browser on Windows,
 * captures a freeze-frame JPEG preview via WebView2 `CapturePreview` before
 * hiding the native child HWND so the webpage remains visible behind overlays.
 */
export function useWebviewSync(
  containerRef: RefObject<HTMLDivElement | null>,
  tabs: BrowserTab[],
  activeTabId: string | null,
  presentation: BrowserSurfacePresentation,
): WebviewSyncState {
  const latestTabsRef = useRef(tabs);
  const [snapshot, setSnapshot] = useState<WebviewSyncState>({
    snapshotUrl: null,
    snapshotTabId: null,
  });
  const snapshotTabIdRef = useRef<string | null>(null);
  const snapshotValueRef = useRef<string | null>(null);
  const wasVisibleTabRef = useRef<string | null>(null);
  const mountIdRef = useRef(0);

  useEffect(() => {
    latestTabsRef.current = tabs;
  }, [tabs]);

  useEffect(() => {
    if (isDemoMode) return;
    const mountId = ++activeSyncMountId;
    mountIdRef.current = mountId;

    return () => {
      // Only hide tabs if no newer instance immediately remounted (e.g. StrictMode).
      const tabsToHide = latestTabsRef.current.filter((tab) => !tab.isNewTab);
      window.queueMicrotask(() => {
        if (activeSyncMountId !== mountId) return;
        tabsToHide.forEach((tab) => {
          Webview.getByLabel(tab.id)
            .then((webview) => {
              if (activeSyncMountId !== mountId) return;
              return webview?.hide().catch(() => undefined);
            })
            .catch(() => undefined);
        });
      });
    };
  }, []);

  const tabTopologyKey = tabs.map((tab) => `${tab.id}:${Boolean(tab.isNewTab)}`).join('|');

  useEffect(() => {
    if (isDemoMode) {
      return;
    }

    let resizeObserver: ResizeObserver | null = null;
    let isSyncing = false;
    let pendingSync = false;
    let isMounted = true;
    let rafId: number | null = null;

    const clearSnapshot = () => {
      if (snapshotValueRef.current !== null || snapshotTabIdRef.current !== null) {
        snapshotValueRef.current = null;
        snapshotTabIdRef.current = null;
        setSnapshot({ snapshotUrl: null, snapshotTabId: null });
      }
    };

    const scheduleSync = () => {
      if (!isMounted || rafId !== null) return;
      rafId = window.requestAnimationFrame(() => {
        rafId = null;
        void syncWebviews();
      });
    };

    const syncWebviews = async () => {
      if (!isMounted) return;
      if (isSyncing) {
        pendingSync = true;
        return;
      }
      isSyncing = true;
      const currentTabs = latestTabsRef.current;

      try {
        if (presentation.visibility === 'hidden') {
          const activeTab = currentTabs.find((tab) => tab.id === activeTabId);
          const previousVisibleTabId = wasVisibleTabRef.current;
          const captureSourceTabId =
            previousVisibleTabId &&
            currentTabs.some((tab) => tab.id === previousVisibleTabId && !tab.isNewTab)
              ? previousVisibleTabId
              : null;

          if (!presentation.freezeSurface || !activeTab || activeTab.isNewTab) {
            clearSnapshot();
          } else if (captureSourceTabId && snapshotTabIdRef.current !== captureSourceTabId) {
            try {
              const preview = await commands.browserCaptureTabPreview(captureSourceTabId);
              if (!isMounted) return;
              if (preview) {
                snapshotTabIdRef.current = captureSourceTabId;
                snapshotValueRef.current = preview;
                setSnapshot({ snapshotUrl: preview, snapshotTabId: captureSourceTabId });
                await waitForNextPaint();
                if (!isMounted) return;
              } else {
                clearSnapshot();
              }
            } catch {
              // Fall back to hiding without a snapshot if capture is unavailable.
              clearSnapshot();
            }
          } else if (
            !captureSourceTabId &&
            snapshotTabIdRef.current !== null &&
            snapshotTabIdRef.current !== activeTabId
          ) {
            // Switching tabs while already frozen must never show the previous tab's snapshot.
            clearSnapshot();
          }

          wasVisibleTabRef.current = null;

          for (const tab of currentTabs) {
            if (!isMounted) break;
            if (tab.isNewTab) continue;

            try {
              const webview = await Webview.getByLabel(tab.id);
              if (!isMounted) return;
              await webview?.hide();
            } catch (hideErr) {
              console.error(`[Browser] Error hiding webview ${tab.id}:`, hideErr);
            }
          }
          return;
        }

        if (!containerRef.current) return;
        const rect = containerRef.current.getBoundingClientRect();
        if (rect.width === 0 || rect.height === 0) return;

        let activeShown = false;

        for (const tab of currentTabs) {
          if (!isMounted) break;
          if (tab.isNewTab) continue;
          try {
            const webview = await Webview.getByLabel(tab.id);
            if (!isMounted) return;
            if (webview) {
              if (tab.id === activeTabId) {
                try {
                  await webview.setSize(new LogicalSize(rect.width, rect.height));
                  if (!isMounted) return;
                  await webview.setPosition(new LogicalPosition(rect.left, rect.top));
                  if (!isMounted) return;
                  await webview.show();
                  activeShown = true;
                  wasVisibleTabRef.current = tab.id;
                  if (
                    isMounted &&
                    presentation.focus === 'browser' &&
                    document.hasFocus() &&
                    (document.activeElement === document.body ||
                      document.activeElement === document.documentElement)
                  ) {
                    await webview.setFocus();
                  }
                } catch (innerErr) {
                  console.error(
                    `[Browser] Error modifying webview properties for ${tab.id}:`,
                    innerErr,
                  );
                }
              } else {
                try {
                  await webview.hide();
                } catch (hideErr) {
                  console.error(`[Browser] Error hiding webview ${tab.id}:`, hideErr);
                }
              }
            }
          } catch (err) {
            console.error(`[Browser] Failed to get/sync webview ${tab.id}:`, err);
          }
        }

        if (
          isMounted &&
          (activeShown || !activeTabId || currentTabs.find((t) => t.id === activeTabId)?.isNewTab)
        ) {
          clearSnapshot();
        }
      } finally {
        isSyncing = false;
        if (pendingSync && isMounted) {
          pendingSync = false;
          scheduleSync();
        }
      }
    };

    if (containerRef.current) {
      resizeObserver = new ResizeObserver(scheduleSync);
      resizeObserver.observe(containerRef.current);
    }

    window.addEventListener('resize', scheduleSync);

    // Initial sync
    void syncWebviews();

    return () => {
      isMounted = false;
      if (rafId !== null) window.cancelAnimationFrame(rafId);
      if (resizeObserver) resizeObserver.disconnect();
      window.removeEventListener('resize', scheduleSync);
    };
  }, [containerRef, tabTopologyKey, activeTabId, presentation]);

  return snapshot;
}
