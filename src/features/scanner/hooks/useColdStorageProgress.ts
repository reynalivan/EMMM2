import { useEffect, useState } from 'react';
import { listen } from '@tauri-apps/api/event';
import { isDemoMode } from '@/shared/lib/appMode';

export interface ColdStorageProgressEvent {
  gameId: string;
  current: number;
  total: number;
  modName: string;
  phase: string;
}

export function useColdStorageProgress(gameId: string) {
  const [progress, setProgress] = useState<ColdStorageProgressEvent | null>(null);

  useEffect(() => {
    if (isDemoMode) return;
    let active = true;
    let unlisten: (() => void) | undefined;

    void listen<ColdStorageProgressEvent>('cold-storage:progress', (event) => {
      if (!active || event.payload.gameId !== gameId) return;
      setProgress(event.payload);
    }).then((dispose) => {
      if (active) unlisten = dispose;
      else dispose();
    });

    return () => {
      active = false;
      unlisten?.();
    };
  }, [gameId]);

  return {
    progress,
    clearProgress: () => setProgress(null),
  };
}
