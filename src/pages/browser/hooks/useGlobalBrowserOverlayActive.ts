import { useEffect, useState } from 'react';

const OVERLAY_SELECTOR = 'dialog[open], [aria-modal="true"], [data-browser-overlay="true"]';

function hasActiveDocumentOverlay(): boolean {
  if (typeof document === 'undefined' || !document.body) return false;
  return document.body.querySelector(OVERLAY_SELECTOR) !== null;
}

/**
 * Watches the document for any open modal dialog, drawer, or floating overlay
 * (including app-wide overlays in `AppGlobalOverlays` and TopBar popovers) so
 * the native WebView2 child surface freezes into a snapshot and yields z-order.
 */
export function useGlobalBrowserOverlayActive(): boolean {
  const [hasOverlay, setHasOverlay] = useState<boolean>(() => hasActiveDocumentOverlay());

  useEffect(() => {
    if (typeof document === 'undefined' || !document.body) return;

    let rafId: number | null = null;
    const sync = () => {
      rafId = null;
      const next = hasActiveDocumentOverlay();
      setHasOverlay((prev) => (prev === next ? prev : next));
    };

    const scheduleSync = () => {
      if (rafId !== null) return;
      rafId = window.requestAnimationFrame(sync);
    };

    sync();

    const observer = new MutationObserver(scheduleSync);
    observer.observe(document.body, {
      childList: true,
      subtree: true,
      attributes: true,
      attributeFilter: ['open', 'aria-modal', 'data-browser-overlay'],
    });

    return () => {
      observer.disconnect();
      if (rafId !== null) window.cancelAnimationFrame(rafId);
    };
  }, []);

  return hasOverlay;
}
