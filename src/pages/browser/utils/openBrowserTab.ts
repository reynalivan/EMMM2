import { commands } from '@/shared/api/tauri/bindings';
import { useAppStore } from '@/app/store';
import { adoptOpenedBrowserTab, useBrowserStore } from '@/entities/browser';

export { adoptOpenedBrowserTab };

export async function openBrowserTabForSession({
  url,
  title,
  replaceTabId,
}: {
  url: string;
  title: string;
  replaceTabId?: string;
}): Promise<string | null> {
  const store = useBrowserStore.getState();
  const owner = { gameId: store.gameId, generation: store.generation };
  if (!owner.gameId || useAppStore.getState().activeGameId !== owner.gameId) return null;
  const label = await commands.browserOpenTab(url, null);
  const adopted = await adoptOpenedBrowserTab({
    label,
    url,
    title,
    expectedGameId: owner.gameId,
    owner,
    replaceTabId,
  });
  return adopted ? label : null;
}
