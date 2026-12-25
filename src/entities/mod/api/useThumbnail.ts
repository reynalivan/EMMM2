/**
 * Hook for lazily fetching mod thumbnails.
 *
 * Thumbnails are resolved per-card AFTER the folder list renders,
 * so the grid appears instantly with skeleton placeholders while
 * thumbnails stream in.
 *
 * Requests issued in the same animation frame (one grid page mounting)
 * are coalesced into a single `get_mod_thumbnails` IPC call instead of
 * one round-trip per card.
 */

import { useQuery } from '@tanstack/react-query';
import { commands } from '@/shared/api/tauri/bindings';
import { getFileUrl } from '@/shared/lib/utils';
import { thumbnailKeys } from '../model/queryKeys';

/** Must match `MAX_THUMBNAIL_BATCH` in `thumbnail_cmds.rs`. */
const MAX_BATCH = 64;

interface PendingRequest {
  folderPath: string;
  resolve: (path: string | null) => void;
  reject: (error: unknown) => void;
}

const pendingByGame = new Map<string, PendingRequest[]>();
let flushScheduled = false;

function scheduleFlush() {
  if (flushScheduled) return;
  flushScheduled = true;
  const run = () => {
    flushScheduled = false;
    const batches = [...pendingByGame.entries()];
    pendingByGame.clear();
    for (const [gameId, requests] of batches) {
      for (let i = 0; i < requests.length; i += MAX_BATCH) {
        void flushChunk(gameId, requests.slice(i, i + MAX_BATCH));
      }
    }
  };
  if (typeof requestAnimationFrame === 'function') requestAnimationFrame(run);
  else setTimeout(run, 0);
}

async function flushChunk(gameId: string, chunk: PendingRequest[]) {
  try {
    const results = await commands.getModThumbnails(
      gameId,
      chunk.map((r) => r.folderPath),
    );
    chunk.forEach((request, index) => request.resolve(results[index] ?? null));
  } catch (error) {
    chunk.forEach((request) => request.reject(error));
  }
}

function requestThumbnailPath(gameId: string, folderPath: string): Promise<string | null> {
  return new Promise((resolve, reject) => {
    const list = pendingByGame.get(gameId) ?? [];
    list.push({ folderPath, resolve, reject });
    pendingByGame.set(gameId, list);
    scheduleFlush();
  });
}

/**
 * Lazily fetch the cached WebP thumbnail for a single mod folder.
 *
 * @param gameId - The ID of the currently active game
 * @param folderPath - Absolute path to the mod folder
 * @param enabled - Whether to fetch (default true)
 */
export function useThumbnail(gameId: string, folderPath: string, enabled = true) {
  return useQuery<string | null>({
    queryKey: thumbnailKeys.folder(folderPath, gameId),
    queryFn: async () => {
      const res = await requestThumbnailPath(gameId, folderPath);
      return res ? getFileUrl(res) || null : null;
    },
    enabled: enabled && !!gameId && !!folderPath.trim(),
    staleTime: Infinity, // never auto-refetch; invalidate explicitly
    gcTime: 10 * 60_000, // 10 min garbage collection
    refetchOnWindowFocus: false,
    retry: 1,
  });
}
