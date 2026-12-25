import type { QueryClient } from '@tanstack/react-query';
import i18next from '@/shared/i18n/config';
import { modHealthKeys } from '@/entities/mod';
import { canonicalPathKey } from '@/shared/lib/pathKey';
import {
  cancelRuntimeDescriptorQueries,
  publishRuntimeDescriptor,
} from '@/shared/lib/queryRefresh';
import type { RuntimeEffectDescriptor, RuntimeRefreshEvent } from '@/shared/lib/runtimeEffects';
import { toast } from '@/shared/ui/toast';
import { buildRefreshDescriptor } from '../optimistic/descriptorBuilders';
import {
  WorkspaceProjectionNeedsRepairError,
  WorkspaceRootEpochChangedError,
} from './workspaceProjectionTracker';
import {
  isWorkspaceGameCurrent,
  projectionTracker,
  waitForWorkspaceProjection,
} from './workspaceSwitchIntentHelpers';

export interface SwitchRefreshRequest {
  gameId?: string;
  sourceEpoch?: string;
  diskRevision: number | null;
  descriptor: RuntimeEffectDescriptor | null;
  affectedPaths: string[];
  onSyncError?: (error: unknown) => void;
  shouldNotifySyncError?: () => boolean;
  callbackKey?: string;
  afterEpochVerification?: () => void;
  skipExplorerPages?: boolean;
}

type SwitchCancellationResult = { ok: true } | { ok: false; error: unknown };

interface PendingSwitchRefresh {
  sourceEpoch?: string;
  diskRevision: number | null;
  version: number;
  events: Set<RuntimeRefreshEvent>;
  healthKeys: Map<string, readonly unknown[]>;
  errorCallbacks: Map<string, { onError?: (error: unknown) => void; shouldNotify?: () => boolean }>;
  verifiedEffects: Map<string, { order: number; apply: () => void }>;
  cancellation: Promise<SwitchCancellationResult>;
  completion: Promise<void>;
  resolve: () => void;
  reject: (error: unknown) => void;
  wake?: () => void;
  skipExplorerPages: boolean;
}

const pendingSwitchRefreshes = new WeakMap<QueryClient, Map<string, PendingSwitchRefresh>>();
const runningSwitchRefreshes = new WeakMap<QueryClient, Map<string, Promise<void>>>();
const SYNC_REPAIR_WARNING_DEDUPE_MS = 30_000;
const SYNC_REPAIR_WARNING_DURATION_MS = 7_000;
const MAX_RECENT_SYNC_REPAIR_WARNINGS = 64;
const recentSyncRepairWarnings = new Map<string, number>();
let unkeyedCallbackSeq = 0;

function cancelDescriptor(
  queryClient: QueryClient,
  descriptor: RuntimeEffectDescriptor,
  skipExplorerPages: boolean,
): Promise<void> {
  return skipExplorerPages
    ? cancelRuntimeDescriptorQueries(queryClient, descriptor, { skipExplorerPages: true })
    : cancelRuntimeDescriptorQueries(queryClient, descriptor);
}

function publishDescriptor(
  queryClient: QueryClient,
  descriptor: RuntimeEffectDescriptor,
  skipExplorerPages: boolean,
): Promise<void> {
  return skipExplorerPages
    ? publishRuntimeDescriptor(queryClient, descriptor, 'active', { skipExplorerPages: true })
    : publishRuntimeDescriptor(queryClient, descriptor, 'active');
}

function showWorkspaceSwitchRepairWarning(gameKey: string, sourceEpoch?: string): void {
  const key = JSON.stringify([gameKey, sourceEpoch]);
  const now = Date.now();
  const lastShownAt = recentSyncRepairWarnings.get(key);
  if (lastShownAt !== undefined && now - lastShownAt < SYNC_REPAIR_WARNING_DEDUPE_MS) return;
  if (
    recentSyncRepairWarnings.size >= MAX_RECENT_SYNC_REPAIR_WARNINGS &&
    !recentSyncRepairWarnings.has(key)
  ) {
    const oldestKey = recentSyncRepairWarnings.keys().next().value;
    if (oldestKey !== undefined) recentSyncRepairWarnings.delete(oldestKey);
  }
  recentSyncRepairWarnings.delete(key);
  recentSyncRepairWarnings.set(key, now);
  toast.warning(
    i18next.t('common:reconcile.workspace_switch_needs_repair'),
    SYNC_REPAIR_WARNING_DURATION_MS,
  );
}

// Keep a cancellation failure explicit without an unhandled rejection during retry backoff.
function captureSwitchCancellation(promise: Promise<unknown>): Promise<SwitchCancellationResult> {
  return promise.then(
    () => ({ ok: true }),
    (error: unknown) => ({ ok: false, error }),
  );
}

/** Shared revision barrier and union refresh: a failed burst owns one retry timer. */
export function scheduleWorkspaceSwitchRefresh(
  queryClient: QueryClient,
  request: SwitchRefreshRequest,
): Promise<void> {
  const gameKey = request.gameId ?? '';
  if (request.gameId && !isWorkspaceGameCurrent(request.gameId)) return Promise.resolve();
  const pendingByGame =
    pendingSwitchRefreshes.get(queryClient) ?? new Map<string, PendingSwitchRefresh>();
  pendingSwitchRefreshes.set(queryClient, pendingByGame);
  let pending = pendingByGame.get(gameKey);
  if (pending && pending.sourceEpoch !== request.sourceEpoch) {
    pending.reject(new WorkspaceRootEpochChangedError());
    pendingByGame.delete(gameKey);
    pending.wake?.();
    pending = undefined;
  }
  const isNew = !pending;
  if (!pending) {
    let resolve!: () => void;
    let reject!: (error: unknown) => void;
    const completion = new Promise<void>((onResolve, onReject) => {
      resolve = onResolve;
      reject = onReject;
    });
    pending = {
      sourceEpoch: request.sourceEpoch,
      diskRevision: request.diskRevision,
      version: 0,
      events: new Set(),
      healthKeys: new Map(),
      errorCallbacks: new Map(),
      verifiedEffects: new Map(),
      cancellation: Promise.resolve({ ok: true }),
      completion,
      resolve,
      reject,
      skipExplorerPages: Boolean(request.skipExplorerPages),
    };
    pendingByGame.set(gameKey, pending);
  } else {
    pending.skipExplorerPages = pending.skipExplorerPages && Boolean(request.skipExplorerPages);
  }
  pending.version += 1;
  if (request.diskRevision !== null)
    pending.diskRevision = Math.max(pending.diskRevision ?? 0, request.diskRevision);
  for (const event of request.descriptor?.refreshEvents ?? []) pending.events.add(event);
  const newHealthKeys = request.gameId
    ? request.affectedPaths.map((path) => modHealthKeys.report(request.gameId!, path))
    : [];
  for (const key of newHealthKeys) pending.healthKeys.set(JSON.stringify(key), key);
  const sortedPathsKey = request.affectedPaths
    .map((path) => canonicalPathKey(path) ?? path)
    .sort()
    .join('|');
  const unkeyedScopeKey = `__unkeyed:${pending.version}:${++unkeyedCallbackSeq}`;
  {
    // Replacing the same scope's callback keeps rage-click failure bookkeeping bounded.
    const scopeKey = request.callbackKey ?? (sortedPathsKey || unkeyedScopeKey);
    pending.errorCallbacks.set(scopeKey, {
      onError: request.onSyncError,
      shouldNotify: request.shouldNotifySyncError,
    });
  }
  if (request.afterEpochVerification) {
    pending.verifiedEffects.set(request.callbackKey ?? unkeyedScopeKey, {
      order: request.diskRevision ?? pending.version,
      apply: request.afterEpochVerification,
    });
  }
  const cancellation = captureSwitchCancellation(
    Promise.all([
      request.descriptor
        ? cancelDescriptor(queryClient, request.descriptor, Boolean(request.skipExplorerPages))
        : Promise.resolve(),
      ...newHealthKeys.map((queryKey) => queryClient.cancelQueries({ queryKey })),
    ]),
  );
  pending.cancellation = Promise.all([pending.cancellation, cancellation]).then(
    ([prior, latest]) => (prior.ok ? latest : prior),
  );
  if (isNew) {
    const owner = pending;
    queueMicrotask(() => {
      void drainWorkspaceSwitchRefresh(queryClient, request.gameId, pendingByGame, gameKey, owner);
    });
  }
  return pending.completion;
}

async function drainWorkspaceSwitchRefresh(
  queryClient: QueryClient,
  gameId: string | undefined,
  pendingByGame: Map<string, PendingSwitchRefresh>,
  gameKey: string,
  pending: PendingSwitchRefresh,
): Promise<void> {
  let retryMs = 250;
  let retryCancellation = false;
  const retry = async (error: unknown) => {
    for (const callback of pending.errorCallbacks.values()) callback.onError?.(error);
    console.warn('[WorkspaceSwitch] Shared refresh pending; retrying:', error);
    await new Promise<void>((resolve) => {
      const timer = setTimeout(resolve, retryMs);
      pending.wake = () => {
        clearTimeout(timer);
        resolve();
      };
    });
    pending.wake = undefined;
    retryMs = Math.min(retryMs * 2, 30_000);
  };
  try {
    while (pendingByGame.get(gameKey) === pending) {
      if (gameId && !isWorkspaceGameCurrent(gameId)) {
        pending.resolve();
        return;
      }
      try {
        if (retryCancellation) {
          pending.cancellation = captureSwitchCancellation(
            Promise.all([
              pending.events.size
                ? cancelDescriptor(
                    queryClient,
                    buildRefreshDescriptor([...pending.events]),
                    pending.skipExplorerPages,
                  )
                : Promise.resolve(),
              ...[...pending.healthKeys.values()].map((queryKey) =>
                queryClient.cancelQueries({ queryKey }),
              ),
            ]),
          );
        }
        try {
          const cancellation = await pending.cancellation;
          if (!cancellation.ok) throw cancellation.error;
          retryCancellation = false;
        } catch (error) {
          retryCancellation = true;
          throw error;
        }
        const version = pending.version;
        if (gameId && pending.sourceEpoch !== undefined) {
          await projectionTracker.verifyEpoch(gameId, pending.sourceEpoch);
        }
        if (pendingByGame.get(gameKey) !== pending) return;
        if (gameId && !isWorkspaceGameCurrent(gameId)) {
          pending.resolve();
          return;
        }
        for (const effect of [...pending.verifiedEffects.values()].sort(
          (left, right) => left.order - right.order,
        ))
          effect.apply();
        pending.verifiedEffects.clear();
        if (gameId && pending.diskRevision !== null) {
          await waitForWorkspaceProjection(gameId, pending.diskRevision, pending.sourceEpoch);
        }
        if (pendingByGame.get(gameKey) !== pending) return;
        if (gameId && !isWorkspaceGameCurrent(gameId)) {
          pending.resolve();
          return;
        }
        const runningByGame =
          runningSwitchRefreshes.get(queryClient) ?? new Map<string, Promise<void>>();
        runningSwitchRefreshes.set(queryClient, runningByGame);
        await runningByGame.get(gameKey)?.catch(() => undefined);
        if (pendingByGame.get(gameKey) !== pending) return;
        if (gameId && !isWorkspaceGameCurrent(gameId)) {
          pending.resolve();
          return;
        }
        const refresh = Promise.all([
          ...[...pending.healthKeys.values()].map((queryKey) =>
            queryClient.invalidateQueries({ queryKey, refetchType: 'active' }),
          ),
          pending.events.size
            ? publishDescriptor(
                queryClient,
                buildRefreshDescriptor([...pending.events]),
                pending.skipExplorerPages,
              )
            : Promise.resolve(),
        ]).then(() => undefined);
        runningByGame.set(gameKey, refresh);
        try {
          await refresh;
          if (gameId && !isWorkspaceGameCurrent(gameId)) {
            pending.resolve();
            return;
          }
          if (version === pending.version) {
            pending.resolve();
            return;
          }
          retryMs = 250;
        } finally {
          if (runningByGame.get(gameKey) === refresh) runningByGame.delete(gameKey);
        }
      } catch (error) {
        if (
          error instanceof WorkspaceRootEpochChangedError ||
          error instanceof WorkspaceProjectionNeedsRepairError
        )
          throw error;
        if (pendingByGame.get(gameKey) !== pending) return;
        if (gameId && !isWorkspaceGameCurrent(gameId)) {
          pending.resolve();
          return;
        }
        await retry(error);
      }
    }
  } catch (error) {
    if (
      error instanceof WorkspaceProjectionNeedsRepairError &&
      pendingByGame.get(gameKey) === pending &&
      (!gameId || isWorkspaceGameCurrent(gameId))
    ) {
      for (const callback of pending.errorCallbacks.values()) callback.onError?.(error);
      if (
        pending.diskRevision !== null &&
        [...pending.errorCallbacks.values()].some((callback) => callback.shouldNotify?.() !== false)
      ) {
        showWorkspaceSwitchRepairWarning(gameKey, pending.sourceEpoch);
      }
    }
    pending.reject(error);
  } finally {
    if (pendingByGame.get(gameKey) === pending) pendingByGame.delete(gameKey);
  }
}
