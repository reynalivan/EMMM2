import { Webview } from '@tauri-apps/api/webview';
import { useAppStore } from '@/app/store';
import { useBrowserStore, type BrowserSession } from '../model/useBrowserStore';

/**
 * Adopts an already-opened backend Webview label into `useBrowserStore`,
 * guarding against game switches and closing orphaned Webviews if stale.
 */
export async function adoptOpenedBrowserTab({
  label,
  url,
  title,
  expectedGameId,
  owner,
  replaceTabId,
}: {
  label: string;
  url: string;
  title: string;
  expectedGameId: string | null;
  owner?: BrowserSession;
  replaceTabId?: string;
}): Promise<boolean> {
  const store = useBrowserStore.getState();
  if (!expectedGameId || useAppStore.getState().activeGameId !== expectedGameId) {
    const webview = await Webview.getByLabel(label);
    await webview?.close();
    return false;
  }

  if (store.gameId === null) {
    store.setGameContext(expectedGameId);
  } else if (store.gameId !== expectedGameId) {
    const webview = await Webview.getByLabel(label);
    await webview?.close();
    return false;
  }

  const latestStore = useBrowserStore.getState();
  if (latestStore.tabs.some((tab) => tab.id === label)) {
    if (url) {
      latestStore.updateTab(label, { url });
    }
    latestStore.setActiveTab(label);
    return true;
  }

  const tab = { id: label, url, title };
  const published = replaceTabId
    ? latestStore.replaceTab(replaceTabId, tab, owner)
    : latestStore.addTab(tab, owner);
  if (!published) {
    const webview = await Webview.getByLabel(label);
    await webview?.close();
    return false;
  }
  return true;
}
