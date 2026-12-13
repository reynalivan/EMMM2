import type { Query, QueryClient } from '@tanstack/react-query';
import type { RuntimeEffectDescriptor, RuntimeRefreshEvent } from './runtimeEffects';

// FE runtime refresh bus only.
// Disk Reconcile event handlers or explicit non-filesystem mutations publish into this layer.
export type QueryRefetchType = 'active' | 'inactive' | 'all' | 'none';

export const runtimeQueryKeys = {
  workspaceViewModel: ['workspace', 'mods'] as const,
  workspaceStructure: ['workspace', 'mods', 'structure'] as const,
  workspacePreviews: ['workspace', 'mods', 'preview'] as const,
  folderStructure: ['mod-folders'] as const,
  folderMetadata: ['mod-folders'] as const,
  objectRows: ['objects', 'list'] as const,
  objectCounts: ['objects', 'counts'] as const,
  collectionRuntime: ['v2-collection-runtime'] as const,
  collections: ['v2-collections'] as const,
  dashboard: ['dashboard-stats'] as const,
  activeKeybindings: ['active-keybindings'] as const,
  previewDetails: ['details'] as const,
  thumbnails: ['thumbnails'] as const,
  conflicts: ['conflicts'] as const,
  trash: ['trash'] as const,
  settings: ['settings'] as const,
  browserDownloads: ['browser-downloads'] as const,
  browserLibrary: ['browser-library'] as const,
  browserHomepage: ['browser_homepage'] as const,
  catalogPack: ['catalog-pack'] as const,
  dedupAll: ['dedup'] as const,
  dedupReport: ['dedup', 'report'] as const,
};

export type RuntimeRefreshScope = keyof typeof runtimeQueryKeys;

interface RefreshRuntimeQueriesOptions {
  refetchType?: QueryRefetchType;
  scopes: RuntimeRefreshScope[];
  skipExplorerPages?: boolean;
}

interface PublishRuntimeEventsOptions {
  refetchType?: QueryRefetchType;
  events: RuntimeRefreshEvent[];
  skipExplorerPages?: boolean;
}

interface PendingRuntimeRefresh {
  promise: Promise<void>;
  resolve: () => void;
  reject: (error: unknown) => void;
  refetchType: QueryRefetchType;
  scopes: Set<RuntimeRefreshScope>;
  skipExplorerPages: boolean;
}

const runtimeEventScopes: Record<RuntimeRefreshEvent, RuntimeRefreshScope[]> = {
  workspaceChanged: ['workspaceViewModel', 'objectRows', 'objectCounts'],
  objectRowsChanged: ['workspaceViewModel', 'objectRows', 'objectCounts'],
  folderStructureChanged: [
    'workspaceViewModel',
    'folderStructure',
    'objectRows',
    'objectCounts',
    'previewDetails',
  ],
  folderMetadataChanged: ['workspaceViewModel', 'folderMetadata', 'previewDetails'],
  previewChanged: ['previewDetails'],
  thumbnailChanged: ['thumbnails', 'previewDetails'],
  conflictsChanged: ['conflicts'],
  runtimeStateChanged: ['collectionRuntime', 'workspaceViewModel', 'objectRows', 'objectCounts'],
  collectionsChanged: ['collections', 'collectionRuntime'],
  dashboardChanged: ['dashboard'],
  activeKeybindingsChanged: ['activeKeybindings'],
  trashChanged: ['trash'],
  settingsChanged: ['settings'],
  browserDownloadsChanged: ['browserDownloads'],
  browserHomepageChanged: ['browserHomepage'],
  dedupChanged: ['dedupAll'],
  dedupReportChanged: ['dedupReport'],
  scannerChanged: ['folderStructure', 'trash', 'conflicts', 'dedupAll', 'dedupReport'],
};

const pendingRuntimeRefreshes = new WeakMap<QueryClient, PendingRuntimeRefresh>();

export async function refreshStartupReadModels(
  queryClient: QueryClient,
  gameId: string,
  isCurrent: () => boolean,
): Promise<void> {
  const predicate = (query: Query) => {
    if (!isCurrent()) return false;
    const [domain, kind, queryGameId] = query.queryKey;
    if (
      domain === 'dashboard-stats' ||
      domain === 'active-keybindings' ||
      domain === 'conflicts' ||
      domain === 'object-identity-suggestions'
    )
      return kind === gameId;
    if (domain === 'v2-collection-runtime') return queryGameId === gameId;
    return domain === 'v2-collections' && kind === 'list' && queryGameId === gameId;
  };
  if (!isCurrent()) return;
  // An initial fetch without cached data is otherwise reused by invalidation.
  // Cancel first so its late IPC result cannot overwrite the baseline refresh.
  await queryClient.cancelQueries({ predicate });
  if (!isCurrent()) return;
  await queryClient.invalidateQueries({ predicate, refetchType: 'active' }, { throwOnError: true });
}

function queryKeysForScopes(scopes: Iterable<RuntimeRefreshScope>): Array<readonly unknown[]> {
  const uniqueKeys = new Map<string, readonly unknown[]>();
  for (const scope of scopes) {
    const queryKey = runtimeQueryKeys[scope];
    uniqueKeys.set(JSON.stringify(queryKey), queryKey);
  }
  return [...uniqueKeys.values()];
}

function scopesForEvents(events: RuntimeRefreshEvent[]): RuntimeRefreshScope[] {
  return events.flatMap((event) => runtimeEventScopes[event]);
}

// Verified equivalent to the previous hand-written lattice across all 16 pairs:
// 'none' is the identity, and any two differing non-'none' types widen to 'all'.
function mergeRefetchType(current: QueryRefetchType, next: QueryRefetchType): QueryRefetchType {
  if (current === next) return current;
  if (current === 'none') return next;
  if (next === 'none') return current;
  return 'all';
}

function isNonExplorerPageWorkspaceQuery(query: Query): boolean {
  return query.queryKey[2] !== 'explorer-page';
}

async function refreshRuntimeQueriesNow(
  queryClient: QueryClient,
  options: RefreshRuntimeQueriesOptions,
): Promise<void> {
  const refetchType = options.refetchType ?? 'active';
  // Logical scopes may intentionally share one physical query key (for
  // example folder structure and metadata). Deduplicate after resolving the
  // key so a bulk mutation never refetches the same cache entry twice.
  const tasks = queryKeysForScopes(options.scopes).map((queryKey) =>
    queryClient.invalidateQueries({
      queryKey,
      refetchType,
      ...(options.skipExplorerPages && queryKey === runtimeQueryKeys.workspaceViewModel
        ? { predicate: isNonExplorerPageWorkspaceQuery }
        : {}),
    }),
  );

  await Promise.all(tasks);
}

function scheduleRuntimeRefresh(
  queryClient: QueryClient,
  options: RefreshRuntimeQueriesOptions,
): Promise<void> {
  const nextRefetchType = options.refetchType ?? 'active';
  const current = pendingRuntimeRefreshes.get(queryClient);
  if (current) {
    current.refetchType = mergeRefetchType(current.refetchType, nextRefetchType);
    current.skipExplorerPages = current.skipExplorerPages && Boolean(options.skipExplorerPages);
    for (const scope of options.scopes) {
      current.scopes.add(scope);
    }

    return current.promise;
  }

  // ponytail: `Promise.withResolvers` would delete this dance, but it needs
  // `lib: es2024` (project is on es2020) and a Chrome 119+ WebView2 floor.
  let resolvePromise!: () => void;
  let rejectPromise!: (error: unknown) => void;
  const pending: PendingRuntimeRefresh = {
    promise: new Promise<void>((resolve, reject) => {
      resolvePromise = resolve;
      rejectPromise = reject;
    }),
    resolve: resolvePromise,
    reject: rejectPromise,
    refetchType: nextRefetchType,
    scopes: new Set(options.scopes),
    skipExplorerPages: Boolean(options.skipExplorerPages),
  };

  pendingRuntimeRefreshes.set(queryClient, pending);

  queueMicrotask(() => {
    const latest = pendingRuntimeRefreshes.get(queryClient);
    if (!latest || latest !== pending) {
      return;
    }

    pendingRuntimeRefreshes.delete(queryClient);
    void refreshRuntimeQueriesNow(queryClient, {
      scopes: [...latest.scopes],
      refetchType: latest.refetchType,
      skipExplorerPages: latest.skipExplorerPages,
    })
      .then(() => {
        latest.resolve();
      })
      .catch((error: unknown) => {
        latest.reject(error);
      });
  });

  return pending.promise;
}

async function publishRuntimeEvents(
  queryClient: QueryClient,
  options: PublishRuntimeEventsOptions,
): Promise<void> {
  const scopes = scopesForEvents(options.events);
  await scheduleRuntimeRefresh(queryClient, {
    scopes,
    refetchType: options.refetchType,
    skipExplorerPages: options.skipExplorerPages,
  });
}

/** Cancel older reads that could otherwise publish stale data over a committed mutation. */
export async function cancelRuntimeDescriptorQueries(
  queryClient: QueryClient,
  descriptor: RuntimeEffectDescriptor,
  options?: { skipExplorerPages?: boolean },
): Promise<void> {
  const queryKeys = queryKeysForScopes(scopesForEvents(descriptor.refreshEvents));
  await Promise.all(
    queryKeys.map((queryKey) =>
      queryClient.cancelQueries({
        queryKey,
        ...(options?.skipExplorerPages && queryKey === runtimeQueryKeys.workspaceViewModel
          ? { predicate: isNonExplorerPageWorkspaceQuery }
          : {}),
      }),
    ),
  );
}

export async function publishQueryScopes(
  queryClient: QueryClient,
  scopes: RuntimeRefreshScope[],
  refetchType: QueryRefetchType = 'active',
): Promise<void> {
  if (scopes.length === 0) {
    return;
  }

  await scheduleRuntimeRefresh(queryClient, {
    scopes,
    refetchType,
  });
}

export async function publishQueryInvalidations(
  queryClient: QueryClient,
  queryKeys: Array<readonly unknown[]>,
  refetchType: QueryRefetchType,
): Promise<void> {
  if (queryKeys.length === 0) {
    return;
  }

  const uniqueKeys = new Map<string, readonly unknown[]>();
  for (const queryKey of queryKeys) {
    uniqueKeys.set(JSON.stringify(queryKey), queryKey);
  }

  await Promise.all(
    [...uniqueKeys.values()].map((queryKey) =>
      queryClient.invalidateQueries({
        queryKey,
        refetchType,
      }),
    ),
  );
}

export async function publishRuntimeDescriptor(
  queryClient: QueryClient,
  descriptor: RuntimeEffectDescriptor,
  refetchType: QueryRefetchType = 'active',
  options?: { skipExplorerPages?: boolean },
): Promise<void> {
  if (descriptor.refreshEvents.length === 0) {
    return;
  }

  await publishRuntimeEvents(queryClient, {
    events: descriptor.refreshEvents,
    refetchType,
    skipExplorerPages: options?.skipExplorerPages,
  });
}
