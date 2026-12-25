import { useEffect, useRef } from 'react';
import { listen, type Event, type UnlistenFn } from '@tauri-apps/api/event';
import { isDemoMode } from '@/shared/lib/appMode';

/**
 * Subscribes to a Tauri event and returns a disposer.
 *
 * `listen()` resolves asynchronously, so the disposer may run first (React StrictMode,
 * fast unmounts); the late `unlisten` is then called immediately. A rejected subscription
 * is only logged: an unhandled rejection would trigger the global crash-diagnostics prompt
 * and the feature would silently stay dead anyway.
 */
export function subscribeTauriEvent<T>(
  name: string,
  handler: (event: Event<T>) => void,
): () => void {
  let disposed = false;
  let unlisten: UnlistenFn | undefined;
  void listen<T>(name, (event) => {
    if (!disposed) handler(event);
  })
    .then((dispose) => {
      if (disposed) dispose();
      else unlisten = dispose;
    })
    .catch((error: unknown) => {
      console.warn(`Could not subscribe to Tauri event "${name}"`, error);
    });
  return () => {
    disposed = true;
    unlisten?.();
    unlisten = undefined;
  };
}

/** Hook form of {@link subscribeTauriEvent}; the latest `handler` is always used. */
export function useTauriEvent<T>(
  name: string,
  handler: (event: Event<T>) => void,
  enabled = true,
): void {
  const handlerRef = useRef(handler);
  useEffect(() => {
    handlerRef.current = handler;
  }, [handler]);

  useEffect(() => {
    if (!enabled || isDemoMode) return;
    return subscribeTauriEvent<T>(name, (event) => handlerRef.current(event));
  }, [name, enabled]);
}
