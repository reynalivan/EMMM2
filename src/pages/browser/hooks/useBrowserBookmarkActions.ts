import { useEffect, useState } from 'react';
import type { TFunction } from 'i18next';
import { commands, type BrowserBookmark } from '@/shared/api/tauri/bindings';
import { toast } from '@/shared/ui/toast';
import type { useBrowserLibrary } from './useBrowserLibrary';
import type { ConfirmationRequest } from '../components/BrowserOverlays';

interface UseBrowserBookmarkActionsParams {
  activeGameId: string | null;
  activeTab:
    { url: string; title: string; favicon?: string | null; isNewTab?: boolean } | undefined;
  activeBookmark: BrowserBookmark | undefined;
  library: Pick<
    ReturnType<typeof useBrowserLibrary>,
    'addBookmark' | 'deleteBookmark' | 'updateBookmark' | 'clearHistory'
  >;
  requestConfirmation: (message: string, onConfirm: ConfirmationRequest['onConfirm']) => void;
  t: TFunction<['browser', 'layout']>;
}

export function useBrowserBookmarkActions({
  activeGameId,
  activeTab,
  activeBookmark,
  library,
  requestConfirmation,
  t,
}: UseBrowserBookmarkActionsParams) {
  const [adblockEnabled, setAdblockEnabled] = useState(true);
  const [homepageUrl, setHomepageUrl] = useState<string | null>(null);

  useEffect(() => {
    commands
      .browserGetAdblockEnabled()
      .then(setAdblockEnabled)
      .catch((error) => console.error('Failed to load Discover ad-block setting:', error));
  }, []);

  useEffect(() => {
    if (!activeGameId) {
      setHomepageUrl(null);
      return;
    }
    let cancelled = false;
    commands
      .browserGetHomepage(activeGameId)
      .then((url) => {
        if (!cancelled) setHomepageUrl(url);
      })
      .catch((error) => {
        console.error('Failed to load Discover homepage setting:', error);
        if (!cancelled) setHomepageUrl(null);
      });
    return () => {
      cancelled = true;
    };
  }, [activeGameId]);

  const handleToggleBookmark = async () => {
    if (!activeTab || activeTab.isNewTab) return;
    try {
      if (activeBookmark) {
        await library.deleteBookmark.mutateAsync(activeBookmark.id);
      } else {
        await library.addBookmark.mutateAsync({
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
      await library.deleteBookmark.mutateAsync(id);
    } catch (error) {
      console.error('Failed to delete Discover bookmark:', error);
      toast.error(t('tabs.operation_failed'));
    }
  };

  const handleClearHistory = async () => {
    requestConfirmation(t('library.clear_history_confirm'), async () => {
      try {
        await library.clearHistory.mutateAsync();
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
      await library.updateBookmark.mutateAsync(input);
      return true;
    } catch (error) {
      console.error('Failed to update Discover bookmark:', error);
      toast.error(t('tabs.operation_failed'));
      return false;
    }
  };

  return {
    adblockEnabled,
    setAdblockEnabled,
    homepageUrl,
    handleToggleBookmark,
    handleDeleteBookmark,
    handleClearHistory,
    handleUpdateBookmark,
  };
}
