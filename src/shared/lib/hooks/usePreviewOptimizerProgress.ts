import { useEffect, useState } from 'react';
import { isDemoMode } from '@/shared/lib/appMode';
import { subscribeTauriEvent } from './useTauriEvent';

export interface PreviewOptimizerProgressPayload {
  gameId: string;
  processed: number;
  total: number;
  optimized: number;
  skipped: number;
  failed: number;
  done: boolean;
  cancelled: boolean;
}

export const PREVIEW_OPTIMIZER_MIN_DIM = 256;
export const PREVIEW_OPTIMIZER_MAX_DIM = 4096;
export const PREVIEW_OPTIMIZER_DEFAULT_THREADS = 4;

export function buildPreviewOptimizeConfig(params: {
  gameId: string;
  maxDimension: number;
  reoptimize: boolean;
  deleteOriginals: boolean;
}) {
  return {
    game_id: params.gameId,
    max_dimension: Math.min(
      PREVIEW_OPTIMIZER_MAX_DIM,
      Math.max(PREVIEW_OPTIMIZER_MIN_DIM, params.maxDimension),
    ),
    reoptimize: params.reoptimize,
    // Always snapshot previews automatically before optimizing so runs stay reversible.
    create_backup: true,
    delete_originals: params.deleteOriginals,
    thread_count: PREVIEW_OPTIMIZER_DEFAULT_THREADS,
  };
}

export function usePreviewOptimizerProgress(activeGameId: string | null) {
  const [progress, setProgress] = useState<PreviewOptimizerProgressPayload | null>(null);

  useEffect(() => {
    setProgress(null);
  }, [activeGameId]);

  useEffect(() => {
    if (isDemoMode) return;
    return subscribeTauriEvent<PreviewOptimizerProgressPayload>(
      'preview-optimizer:progress',
      (event) => {
        if (event.payload.gameId !== activeGameId) return;
        setProgress(event.payload);
      },
    );
  }, [activeGameId]);

  return { progress, setProgress };
}
