import {
  useEffect,
  useRef,
  type Dispatch,
  type MutableRefObject,
  type SetStateAction,
} from 'react';
import { listen } from '@tauri-apps/api/event';
import type { TFunction } from 'i18next';
import { useBrowserStore } from '@/entities/browser';
import { isDemoMode } from '@/shared/lib/appMode';
import { toast } from '@/shared/ui/toast';
import {
  retainPendingBrowserNavigation,
  type BrowserNavigationUpdate,
} from '../utils/browserNavigation';
import { isAllowedBrowserScheme, isSafeFaviconUrl } from '../utils/browserUrl';

const MAX_DECODED_TEXT_CHARS = 750_000;

export interface BrowserNavigationError {
  label: string;
  url: string;
  status: number;
}

interface UseBrowserWebviewEventsOptions {
  activeTabIdRef: MutableRefObject<string | null>;
  pendingBrowserNavigationRef: MutableRefObject<Map<string, BrowserNavigationUpdate>>;
  setNavigationError: Dispatch<SetStateAction<BrowserNavigationError | null>>;
  setPreviewImageUrl: Dispatch<SetStateAction<string | null>>;
  setDecodedText: Dispatch<SetStateAction<string | null>>;
  onOpenNewWindowTabRef?: MutableRefObject<(url: string) => void>;
  t: TFunction<['browser', 'layout']>;
}

/** Subscribes to native webview events emitted by the backend browser service. */
export function useBrowserWebviewEvents({
  activeTabIdRef,
  pendingBrowserNavigationRef,
  setNavigationError,
  setPreviewImageUrl,
  setDecodedText,
  onOpenNewWindowTabRef,
  t,
}: UseBrowserWebviewEventsOptions): void {
  const tRef = useRef(t);
  useEffect(() => {
    tRef.current = t;
  }, [t]);

  useEffect(() => {
    if (isDemoMode) {
      return;
    }

    let disposed = false;
    const register = (promise: Promise<() => void>) =>
      promise
        .then((unlisten) => {
          if (disposed) {
            unlisten();
          }
          return unlisten;
        })
        .catch(() => undefined);

    const unlistenUrlPromise = listen<{ label: string; url: string; title?: string }>(
      'browser:url-changed',
      (event) => {
        const { label, url, title } = event.payload;
        if (
          !url ||
          (!url.toLowerCase().startsWith('about:blank') && !isAllowedBrowserScheme(url))
        ) {
          return;
        }
        const updates: { url: string; title?: string } = { url };
        if (title?.trim()) {
          updates.title = title;
        }
        const store = useBrowserStore.getState();
        if (store.tabs.some((tab) => tab.id === label)) {
          store.updateTab(label, updates);
        } else {
          retainPendingBrowserNavigation(pendingBrowserNavigationRef.current, label, updates);
        }
        setNavigationError((current) => (current?.label === label ? null : current));
      },
    );

    const unlistenFaviconPromise = listen<{ label: string; favicon: string }>(
      'browser:favicon-changed',
      (event) => {
        if (!isSafeFaviconUrl(event.payload.favicon)) {
          return;
        }
        useBrowserStore
          .getState()
          .updateTab(event.payload.label, { favicon: event.payload.favicon });
      },
    );

    const unlistenLoadingPromise = listen<{ label: string; loading: boolean }>(
      'browser:loading-changed',
      (event) =>
        useBrowserStore
          .getState()
          .updateTab(event.payload.label, { isLoading: event.payload.loading }),
    );

    const unlistenAdblockUpdateFailure = listen('browser:adblock-update-failed', () => {
      toast.warning(tRef.current('tabs.adblock_update_failed'));
    });

    const unlistenNavigationError = listen<{ label: string; url: string; status: number }>(
      'browser:navigation-error',
      (event) => {
        const tab = useBrowserStore
          .getState()
          .tabs.find((candidate) => candidate.id === event.payload.label);
        if (tab?.url === event.payload.url) setNavigationError(event.payload);
      },
    );

    const unlistenImagePreview = listen<{ label: string; url: string }>(
      'browser:preview-image',
      (event) => {
        if (event.payload.label !== activeTabIdRef.current) return;
        try {
          const imageUrl = new URL(event.payload.url);
          if (imageUrl.protocol === 'http:' || imageUrl.protocol === 'https:') {
            setPreviewImageUrl(imageUrl.toString());
          }
        } catch {
          // Ignore malformed URLs from the untrusted browser surface.
        }
      },
    );

    const unlistenBase64Decoded = listen<{ label: string; text: string }>(
      'browser:base64-decoded',
      (event) => {
        if (
          event.payload.label !== activeTabIdRef.current ||
          typeof event.payload.text !== 'string' ||
          event.payload.text.length > MAX_DECODED_TEXT_CHARS
        ) {
          return;
        }
        setDecodedText(event.payload.text);
      },
    );

    const unlistenNewWindow = listen<{ url: string }>('browser:new-window-requested', (event) => {
      if (isAllowedBrowserScheme(event.payload.url)) {
        onOpenNewWindowTabRef?.current?.(event.payload.url);
      }
    });

    const unlistenPromises = [
      unlistenUrlPromise,
      unlistenFaviconPromise,
      unlistenLoadingPromise,
      unlistenAdblockUpdateFailure,
      unlistenNavigationError,
      unlistenImagePreview,
      unlistenBase64Decoded,
      unlistenNewWindow,
    ].map(register);

    return () => {
      disposed = true;
      for (const promise of unlistenPromises) {
        void promise.then((unlisten) => unlisten?.());
      }
    };
  }, [
    activeTabIdRef,
    onOpenNewWindowTabRef,
    pendingBrowserNavigationRef,
    setDecodedText,
    setNavigationError,
    setPreviewImageUrl,
  ]);
}
