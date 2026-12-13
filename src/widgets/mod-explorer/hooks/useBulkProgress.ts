import { useState, useEffect } from 'react';
import { listen } from '@tauri-apps/api/event';
import { isDemoMode } from '@/shared/lib/appMode';

export interface BulkProgressPayload {
  operation_id: string;
  cancellable: boolean;
  label: string;
  current: number;
  total: number;
  active: boolean;
}

export function useBulkProgress() {
  const [progress, setProgress] = useState<BulkProgressPayload>({
    operation_id: '',
    cancellable: false,
    label: '',
    current: 0,
    total: 0,
    active: false,
  });

  useEffect(() => {
    if (isDemoMode) {
      return;
    }

    let disposed = false;
    let unlisten: (() => void) | undefined;
    let hideTimer: ReturnType<typeof setTimeout> | undefined;

    const setupListener = async () => {
      try {
        const stopListening = await listen<BulkProgressPayload>('bulk-progress', (event) => {
          if (disposed) {
            return;
          }
          setProgress(event.payload);

          // Auto-hide when complete
          if (event.payload.active && event.payload.current >= event.payload.total) {
            const completedOperationId = event.payload.operation_id;
            if (hideTimer !== undefined) {
              clearTimeout(hideTimer);
            }
            hideTimer = setTimeout(() => {
              hideTimer = undefined;
              if (!disposed) {
                setProgress((prev) =>
                  prev.operation_id === completedOperationId ? { ...prev, active: false } : prev,
                );
              }
            }, 1500);
          }
        });

        if (disposed) {
          stopListening();
          return;
        }
        unlisten = stopListening;
      } catch {
        // Ignore listener registration errors in non-Tauri or torn-down contexts
      }
    };

    void setupListener();

    return () => {
      disposed = true;
      if (hideTimer !== undefined) {
        clearTimeout(hideTimer);
        hideTimer = undefined;
      }
      unlisten?.();
    };
  }, []);

  return progress;
}
