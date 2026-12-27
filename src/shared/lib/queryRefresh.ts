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
  modInbox: ['mod-inbox'] as const,
};

export type RuntimeRefreshScope = keyof typeof runtimeQueryKeys;

interface RefreshRuntimeQueriesOptions {
  refetchType?: QueryRefetchType;
  scopes: RuntimeRefreshScope[];
  skipExplorerPages?: boolean;
  gameId?: string;
}

interface PublishRuntimeEventsOptions {
  refetchType?: QueryRefetchType;
  events: RuntimeRefreshEvent[];
  skipExplorerPages?: boolean;
  gameId?: string;
}

interface PendingRuntimeRefresh {
  promise: Promise<void>;
  resolve: () => void;
  reject: (error: unknown) => void;
  refetchType: QueryRefetchType;
  scopes: Set<RuntimeRefreshScope>;
  skipExplorerPages: boolean;
  gameId?: string;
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
  modInboxChanged: ['modInbox'],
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
      domain === 'object-identity-suggestions' ||
      domain === 'mod-inbox'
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

function queryMatchesGameScope(query: Query, gameId: string): boolean {
  const [domain, kind, third, fourth] = query.queryKey as readonly unknown[];
  if (
    domain === 'dashboard-stats' ||
    domain === 'active-keybindings' ||
    domain === 'conflicts' ||
    domain === 'mod-inbox' ||
    domain === 'object-identity-suggestions' ||
    domain === 'trash'
  ) {
    return kind === gameId;
  }
  if (domain === 'v2-collection-runtime') {
    return third === gameId;
  }
  if (domain === 'v2-collections') {
    return kind === 'list' ? third === gameId : true;
  }
  if (domain === 'objects') {
    if (kind === 'counts') return third === gameId;
    if (kind === 'list' && typeof third === 'object' && third !== null && 'game_id' in third) {
      return (third as { game_id?: unknown }).game_id === gameId;
    }
    return true;
  }
  if (domain === 'details') {
    return typeof fourth === 'string' ? fourth === gameId : true;
  }
  if (domain === 'workspace' && kind === 'mods') {
    if (third === 'preview') return fourth === gameId;
    if (
      (third === 'structure' || third === 'explorer-page') &&
      typeof fourth === 'object' &&
      fourth !== null &&
      'game_id' in fourth
    ) {
      return (fourth as { game_id?: unknown }).game_id === gameId;
    }
  }
  return true;
}

async function refreshRuntimeQueriesNow(
  queryClient: QueryClient,
  options: RefreshRuntimeQueriesOptions,
): Promise<void> {
  const refetchType = options.refetchType ?? 'active';
  // Logical scopes may intentionally share one physical query key (for
  // example folder structure and metadata). Deduplicate after resolving the
  // key so a bulk mutation never refetches the same cache entry twice.
  const tasks = queryKeysForScopes(options.scopes).map((queryKey) => {
    const skipExplorerPages =
      Boolean(options.skipExplorerPages) && queryKey === runtimeQueryKeys.workspaceViewModel;
    const gameId = options.gameId;
    return queryClient.invalidateQueries({
      queryKey,
      refetchType,
      ...(skipExplorerPages || gameId
        ? {
            predicate: (query: Query) =>
              (!skipExplorerPages || isNonExplorerPageWorkspaceQuery(query)) &&
              (!gameId || queryMatchesGameScope(query, gameId)),
          }
        : {}),
    });
  });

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
    if (current.gameId !== options.gameId) {
      current.gameId = undefined;
    }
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
    gameId: options.gameId,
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
      gameId: latest.gameId,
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

export async function publishRuntimeEvents(
  queryClient: QueryClient,
  options: PublishRuntimeEventsOptions,
): Promise<void> {
  const scopes = scopesForEvents(options.events);
  await scheduleRuntimeRefresh(queryClient, {
    scopes,
    refetchType: options.refetchType,
    skipExplorerPages: options.skipExplorerPages,
    gameId: options.gameId,
  });
}

/** Canonical refresh event set for collection apply / runtime transitions. */
export const COLLECTION_TRANSITION_EVENTS: RuntimeRefreshEvent[] = [
  'workspaceChanged',
  'folderStructureChanged',
  'runtimeStateChanged',
  'collectionsChanged',
  'dashboardChanged',
  'activeKeybindingsChanged',
  'previewChanged',
  'conflictsChanged',
];

/** Canonical refresh event set for Safe Mode / Unsafe Mode transitions. */
export const SAFE_MODE_TRANSITION_EVENTS: RuntimeRefreshEvent[] = [
  'settingsChanged',
  ...COLLECTION_TRANSITION_EVENTS,
];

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

/**
 * Atomic runtime-transition refresh seam: always cancels in-flight queries
 * before publishing invalidations so pre-transition reads cannot overwrite
 * fresh Safe Mode or collection-apply state.
 */
export async function publishRuntimeTransition(
  queryClient: QueryClient,
  events: RuntimeRefreshEvent[],
  options?: { refetchType?: QueryRefetchType; gameId?: string; skipExplorerPages?: boolean },
): Promise<void> {
  if (events.length === 0) return;
  const descriptor: RuntimeEffectDescriptor = {
    rewrites: [],
    invalidatedPaths: [],
    thumbnailPaths: [],
    removedQueryKeys: [],
    invalidatedQueryKeys: [],
    refreshEvents: events,
  };
  await cancelRuntimeDescriptorQueries(queryClient, descriptor, {
    skipExplorerPages: options?.skipExplorerPages,
  });
  await publishRuntimeEvents(queryClient, {
    events,
    refetchType: options?.refetchType ?? 'active',
    gameId: options?.gameId,
    skipExplorerPages: options?.skipExplorerPages,
  });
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
  options?: { skipExplorerPages?: boolean; gameId?: string },
): Promise<void> {
  if (descriptor.refreshEvents.length === 0) {
    return;
  }

  await publishRuntimeEvents(queryClient, {
    events: descriptor.refreshEvents,
    refetchType,
    skipExplorerPages: options?.skipExplorerPages,
    gameId: options?.gameId,
  });
}
