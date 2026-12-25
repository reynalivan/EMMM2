import { useEffect, useState } from 'react';

type IdleWindow = Window & {
  requestIdleCallback?: (callback: () => void, options?: { timeout: number }) => number;
  cancelIdleCallback?: (handle: number) => void;
};

/**
 * Defers non-critical work until the browser is idle (or after `timeoutMs`).
 * Falls back cleanly to `setTimeout` when `requestIdleCallback` is unavailable.
 */
export function useIdleReady(timeoutMs = 1200, enabled = true): boolean {
  const [ready, setReady] = useState(false);

  useEffect(() => {
    if (!enabled) {
      setReady(false);
      return;
    }

    let cancelled = false;
    const markReady = () => {
      if (!cancelled) {
        setReady(true);
      }
    };

    const win = window as IdleWindow;
    if (typeof win.requestIdleCallback === 'function') {
      const idleId = win.requestIdleCallback(markReady, { timeout: timeoutMs });
      return () => {
        cancelled = true;
        win.cancelIdleCallback?.(idleId);
      };
    }

    const timerId = window.setTimeout(markReady, Math.min(timeoutMs, 250));
    return () => {
      cancelled = true;
      window.clearTimeout(timerId);
    };
  }, [enabled, timeoutMs]);

  return ready;
}
