import {
  commands,
  type DiskReconcileReason,
  type DiskReconcileResult,
} from '@/shared/api/tauri/bindings';

export interface CoordinatedDiskReconcileRequest {
  gameId: string;
  reason: DiskReconcileReason;
  scopePaths?: string[] | null;
  forceFull?: boolean;
}

interface QueuedEntry {
  request: Required<CoordinatedDiskReconcileRequest>;
  resolvers: Array<{
    resolve: (result: DiskReconcileResult) => void;
    reject: (error: unknown) => void;
  }>;
  promise: Promise<DiskReconcileResult>;
}

const WATCHER_ERROR_REFRESH_COOLDOWN_MS = 3000;

const inFlightByGame = new Map<string, Promise<DiskReconcileResult>>();
const queuedByGame = new Map<string, QueuedEntry>();
const lastWatcherErrorRefreshByGame = new Map<string, number>();

function mergeScopePaths(
  existing: string[] | null,
  incoming: string[] | null,
  forceFull: boolean,
): string[] | null {
  if (forceFull || existing === null || incoming === null) {
    return null;
  }
  const merged = new Set([...existing, ...incoming]);
  return Array.from(merged);
}

function executeRequest(
  req: Required<CoordinatedDiskReconcileRequest>,
): Promise<DiskReconcileResult> {
  // Disk Reconcile only. Never invokes Deep Match Scanner.
  const promise = commands
    .reconcileDiskStateCmd(req.gameId, req.reason, req.scopePaths, req.forceFull)
    .finally(() => {
      if (inFlightByGame.get(req.gameId) === promise) {
        inFlightByGame.delete(req.gameId);
      }
      const nextQueued = queuedByGame.get(req.gameId);
      if (nextQueued) {
        queuedByGame.delete(req.gameId);
        const nextPromise = executeRequest(nextQueued.request);
        nextPromise.then(
          (res) => {
            for (const waiter of nextQueued.resolvers) waiter.resolve(res);
          },
          (err) => {
            for (const waiter of nextQueued.resolvers) waiter.reject(err);
          },
        );
      }
    });

  inFlightByGame.set(req.gameId, promise);
  return promise;
}

/**
 * Single-flight + coalescing coordinator for `commands.reconcileDiskStateCmd`.
 * Ensures concurrent manual, focus, watcher, and conflict triggers for the same
 * game never stampede the backend per-game lock with duplicate full scans.
 */
export function runCoordinatedDiskReconcile(
  input: CoordinatedDiskReconcileRequest,
): Promise<DiskReconcileResult> {
  const normalized: Required<CoordinatedDiskReconcileRequest> = {
    gameId: input.gameId,
    reason: input.reason,
    scopePaths: input.forceFull ? null : (input.scopePaths ?? null),
    forceFull: Boolean(input.forceFull),
  };

  if (!inFlightByGame.has(normalized.gameId)) {
    return executeRequest(normalized);
  }

  const existing = queuedByGame.get(normalized.gameId);
  if (existing) {
    const mergedForceFull = existing.request.forceFull || normalized.forceFull;
    existing.request = {
      gameId: normalized.gameId,
      reason: normalized.reason === 'ManualRepair' ? 'ManualRepair' : existing.request.reason,
      forceFull: mergedForceFull,
      scopePaths: mergeScopePaths(
        existing.request.scopePaths,
        normalized.scopePaths,
        mergedForceFull,
      ),
    };
    return existing.promise;
  }

  let resolveFn!: (result: DiskReconcileResult) => void;
  let rejectFn!: (error: unknown) => void;
  const resolvers: QueuedEntry['resolvers'] = [];
  const promise = new Promise<DiskReconcileResult>((resolve, reject) => {
    resolveFn = resolve;
    rejectFn = reject;
  });
  resolvers.push({ resolve: resolveFn, reject: rejectFn });
  queuedByGame.set(normalized.gameId, {
    request: normalized,
    resolvers,
    promise,
  });
  return promise;
}

/**
 * Deduplicates frontend watcher-error fallback refreshes against backend catch-up retries.
 */
export function shouldSuppressWatcherErrorRefresh(gameId: string, now = Date.now()): boolean {
  if (inFlightByGame.has(gameId) || queuedByGame.has(gameId)) {
    return true;
  }
  const last = lastWatcherErrorRefreshByGame.get(gameId) ?? 0;
  if (now - last < WATCHER_ERROR_REFRESH_COOLDOWN_MS) {
    return true;
  }
  lastWatcherErrorRefreshByGame.set(gameId, now);
  return false;
}

export function resetDiskReconcileCoordinatorForTests(): void {
  inFlightByGame.clear();
  queuedByGame.clear();
  lastWatcherErrorRefreshByGame.clear();
}
