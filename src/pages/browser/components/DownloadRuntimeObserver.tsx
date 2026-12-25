import { useCallback } from 'react';
import { useAppStore } from '@/app/store';
import { useBrowserStore } from '@/entities/browser';
import { useDownloads } from '../hooks/useDownloads';

/** App-level owner of browser download events and notifications across all workspaces. */
export function DownloadRuntimeObserver() {
  const activeGameId = useAppStore((state) => state.activeGameId);
  const openDownloads = useCallback(() => {
    const appState = useAppStore.getState();
    if (appState.workspaceView === 'browser') {
      useBrowserStore.getState().openDownloadPanel();
      return;
    }
    appState.setWorkspaceView('downloads');
  }, []);

  const openDiscover = useCallback(() => {
    useAppStore.getState().setWorkspaceView('browser');
  }, []);

  useDownloads(activeGameId, {
    subscribe: true,
    showFeedback: true,
    onOpenDownloads: openDownloads,
    onOpenDiscover: openDiscover,
  });

  return null;
}
