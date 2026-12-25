import { useCallback, useEffect, useRef, useState } from 'react';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { isDemoMode } from '@/shared/lib/appMode';
import { formatAppError } from '@/shared/lib/appError';
import { toast } from '@/shared/ui/toast';

export type LaunchPhase = 'starting' | 'pre_launch_hook' | 'launching_game' | 'done' | 'failed';

const LAUNCH_PHASES = new Set<string>([
  'starting',
  'pre_launch_hook',
  'launching_game',
  'done',
  'failed',
]);

function isLaunchPhase(value: unknown): value is LaunchPhase {
  return typeof value === 'string' && LAUNCH_PHASES.has(value);
}

export function useGuardedLaunch() {
  const [isLaunching, setIsLaunching] = useState(false);
  const [launchPhase, setLaunchPhase] = useState<LaunchPhase | null>(null);
  const launchingRef = useRef(false);

  useEffect(() => {
    if (isDemoMode) return;
    let disposed = false;
    let unlisten: UnlistenFn | undefined;

    void listen<string>('launch:phase', (event) => {
      if (disposed || !launchingRef.current) return;
      if (isLaunchPhase(event.payload)) {
        setLaunchPhase(event.payload);
      }
    })
      .then((dispose) => {
        if (disposed) {
          dispose();
        } else {
          unlisten = dispose;
        }
      })
      .catch((error: unknown) => {
        console.warn('Failed to listen for launch:phase events:', error);
      });

    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  const runLaunch = useCallback(async (action: () => Promise<void>) => {
    if (launchingRef.current) return;
    launchingRef.current = true;
    setIsLaunching(true);
    setLaunchPhase('starting');
    try {
      await action();
    } catch (error) {
      toast.error(formatAppError(error));
    } finally {
      launchingRef.current = false;
      setIsLaunching(false);
      setLaunchPhase(null);
    }
  }, []);

  return { isLaunching, launchPhase, runLaunch };
}
