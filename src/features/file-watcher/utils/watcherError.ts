import { setBoundedMapEntry } from './boundedMap';

const WATCHER_ERROR_DEDUPE_MS = 20_000;
const WATCHER_ERROR_DEDUPE_MAX_ENTRIES = 256;
const watcherErrorSeenAt = new Map<string, number>();

export interface WatchErrorPayload {
  type: string;
  game_id: string;
  error: string;
  path?: string | null;
}

export function isDuplicateWatcherError(payload: WatchErrorPayload, now: number): boolean {
  for (const [key, seenAt] of watcherErrorSeenAt) {
    if (now - seenAt > WATCHER_ERROR_DEDUPE_MS) {
      watcherErrorSeenAt.delete(key);
    }
  }

  const key = `${payload.game_id}\u0000${payload.path ?? ''}\u0000${payload.error}`;
  const previous = watcherErrorSeenAt.get(key);
  setBoundedMapEntry(watcherErrorSeenAt, key, now, WATCHER_ERROR_DEDUPE_MAX_ENTRIES);
  return previous !== undefined && now - previous <= WATCHER_ERROR_DEDUPE_MS;
}

export function clearWatcherErrorDedupe(gameId: string): void {
  const prefix = `${gameId}\u0000`;
  for (const key of watcherErrorSeenAt.keys()) {
    if (key.startsWith(prefix)) {
      watcherErrorSeenAt.delete(key);
    }
  }
}
