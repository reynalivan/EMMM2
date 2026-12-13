import type { ModFolder } from '@/entities/game-object';
import {
  toWorkspaceExplorerSelectionInput,
  type WorkspaceExplorerQuery,
  type WorkspaceExplorerSelectionModel,
} from '@/entities/workspace';
import type {
  BulkResult,
  WorkspaceExplorerBulkAction,
  WorkspaceExplorerSelectionInput,
} from '@/shared/api/tauri/bindings.gen';
import {
  formatBulkCancelledMessage,
  formatBulkFailureMessage,
  formatBulkSuccessMessage,
} from '@/shared/lib/hooks/bulkToastMessages';
import { toast } from '@/shared/ui/toast';
import { useAppStore } from '@/app/store';
import {
  normalizeWorkspacePath,
  parseRenameConflict,
  rewriteWorkspacePathValue,
} from '@/features/workspace-runtime';

export interface FolderGridBulkOptions {
  selection: WorkspaceExplorerSelectionModel;
  explorerQuery: WorkspaceExplorerQuery | null;
  listingRevision: string | null;
  selectionStable?: boolean;
  sortedFolders: ModFolder[];
  clearGridSelection: () => void;
  removeGridSelectionPaths: (paths: Iterable<string>) => void;
  openMoveDialog: (folder: ModFolder) => void;
}

export interface BulkExecutionSnapshot {
  gameId: string;
  selection: WorkspaceExplorerSelectionInput;
  intentRevision?: number;
}

type ToggleAction = Extract<WorkspaceExplorerBulkAction, { kind: 'toggle' }>;

export interface ToggleExecutionSnapshot {
  action: ToggleAction;
  execution: BulkExecutionSnapshot;
  overlayPaths: string[];
  selectionIdentity: WorkspaceExplorerSelectionModel;
  listingRevision: string;
  expectedIdentities: [string, string][];
  useCommittedIdentities?: boolean;
}

export interface CompletedToggleReceipt {
  gameId: string;
  queryKey: string;
  listingRevision: string;
  sourcePaths: string[];
  identities: [string, string][];
}

export function sameToggleSelection(
  left: ToggleExecutionSnapshot,
  right: ToggleExecutionSnapshot,
): boolean {
  if (left.execution.gameId !== right.execution.gameId) {
    return false;
  }
  const a = left.execution.selection;
  const b = right.execution.selection;
  if (
    JSON.stringify(a.query) !== JSON.stringify(b.query) ||
    a.selection.mode !== b.selection.mode
  ) {
    return false;
  }

  if (
    left.listingRevision === right.listingRevision &&
    left.selectionIdentity === right.selectionIdentity
  ) {
    return true;
  }

  const aPaths = a.selection.mode === 'explicit' ? a.selection.paths : a.selection.excluded_paths;
  const bPaths = b.selection.mode === 'explicit' ? b.selection.paths : b.selection.excluded_paths;
  const rightPathSet = new Set(bPaths);
  const pathsMatch =
    aPaths.length === bPaths.length && aPaths.every((path) => rightPathSet.has(path));

  if (left.listingRevision === right.listingRevision && pathsMatch) {
    return true;
  }

  if (a.selection.mode !== 'explicit' || b.selection.mode !== 'explicit') {
    return false;
  }
  const leftIdentities = selectedFilesystemIdentities(left);
  const rightIdentities = selectedFilesystemIdentities(right);
  return (
    leftIdentities !== null &&
    rightIdentities !== null &&
    leftIdentities.length === rightIdentities.length &&
    leftIdentities.every((identity, index) => identity === rightIdentities[index])
  );
}

function selectedFilesystemIdentities(snapshot: ToggleExecutionSnapshot): string[] | null {
  if (snapshot.execution.selection.selection.mode !== 'explicit') {
    return null;
  }

  const selectedPaths = snapshot.execution.selection.selection.paths;
  const identityByPath = new Map(snapshot.expectedIdentities);
  const identities: string[] = [];
  for (const path of selectedPaths) {
    const identity = identityByPath.get(path);
    if (identity === undefined) {
      return null;
    }
    identities.push(identity);
  }

  return identities.sort();
}

export function samePathSet(left: string[], right: string[]): boolean {
  if (left.length !== right.length) {
    return false;
  }
  const paths = new Set(left);
  return paths.size === left.length && right.every((path) => paths.has(path));
}

export function createCompletedToggleReceipt(
  snapshot: ToggleExecutionSnapshot,
  result: BulkResult,
): CompletedToggleReceipt | null {
  const selection = snapshot.execution.selection.selection;
  const identities = result.expected_identities;
  const sourcePaths = selection.mode === 'explicit' ? [...selection.paths] : [];
  const rewrites = result.path_rewrites.map(({ old_path, new_path }) => ({
    oldPath: old_path,
    newPath: new_path,
  }));
  if (selection.mode !== 'explicit') {
    return null;
  }
  if (result.path_rewrites.length === 0) {
    return null;
  }
  if (result.cancelled || result.unprocessed_count !== 0) {
    return null;
  }
  if (
    result.processed_count !== selection.paths.length ||
    result.success.length !== selection.paths.length ||
    result.failures.length !== 0
  ) {
    return null;
  }
  if (!identities || identities.length !== selection.paths.length) {
    return null;
  }

  const uniqueIdentityPaths = new Set<string>();
  const identityValues = new Set<string>();
  for (const [path, identity] of identities) {
    if (!path || !identity || uniqueIdentityPaths.has(path) || identityValues.has(identity)) {
      return null;
    }
    uniqueIdentityPaths.add(path);
    identityValues.add(identity);
  }

  const sourceIdentityByPath = new Map(snapshot.expectedIdentities);
  const identityCounts = new Map<string, number>();
  for (const [, identity] of identities) {
    identityCounts.set(identity, (identityCounts.get(identity) ?? 0) + 1);
  }
  const mappedIdentities: [string, string][] = [];
  const mappedPaths = new Set<string>();
  const sourceIdentityValues = new Set<string>();
  for (const sourcePath of sourcePaths) {
    const identity = sourceIdentityByPath.get(sourcePath);
    const rewrittenPath = rewriteWorkspacePathValue(sourcePath, rewrites) ?? sourcePath;
    if (
      !identity ||
      identityCounts.get(identity) !== 1 ||
      sourceIdentityValues.has(identity) ||
      mappedPaths.has(rewrittenPath)
    ) {
      return null;
    }
    sourceIdentityValues.add(identity);
    mappedPaths.add(rewrittenPath);
    mappedIdentities.push([rewrittenPath, identity]);
  }

  return {
    gameId: snapshot.execution.gameId,
    queryKey: JSON.stringify(snapshot.execution.selection.query),
    listingRevision: snapshot.listingRevision,
    sourcePaths: [...selection.paths],
    identities: mappedIdentities,
  };
}

export interface BulkMoveSnapshot extends BulkExecutionSnapshot {
  paths: string[];
}

export function createBulkOperationId(kind: 'toggle' | 'delete'): string {
  return `${kind}-${crypto.randomUUID()}`;
}

export function isActiveGame(gameId: string): boolean {
  return useAppStore.getState().activeGameId === gameId;
}

function normalizedPathKey(path: string): string {
  return normalizeWorkspacePath(path).toLocaleLowerCase('en-US');
}

export function committedMoveSourcePaths(sourcePaths: string[], result: BulkResult): string[] {
  if (
    result.cancelled ||
    result.unprocessed_count > 0 ||
    result.processed_count !== sourcePaths.length ||
    result.success.length + result.failures.length !== sourcePaths.length
  ) {
    return [];
  }

  const failedPaths = new Set(result.failures.map((failure) => normalizedPathKey(failure.path)));
  const committedPaths = sourcePaths.filter((path) => !failedPaths.has(normalizedPathKey(path)));
  return committedPaths.length === result.success.length ? committedPaths : [];
}

export function showBulkResult(action: WorkspaceExplorerBulkAction, result: BulkResult): void {
  if (action.kind === 'move_to_object') {
    return;
  }

  if (result.success.length > 0) {
    const successAction =
      action.kind === 'toggle'
        ? action.enable
          ? 'enabled'
          : 'disabled'
        : action.kind === 'delete'
          ? 'deleted'
          : action.kind === 'set_safety'
            ? action.safe
              ? 'marked_safe'
              : 'marked_unsafe'
            : action.kind === 'set_favorite'
              ? action.favorite
                ? 'favorited'
                : 'unfavorited'
              : action.kind === 'set_pin'
                ? action.pin
                  ? 'pinned'
                  : 'unpinned'
                : 'updated';
    toast.success(formatBulkSuccessMessage(result.success, successAction));
  }
  const reportableFailures = result.failures.filter(
    (failure) => action.kind !== 'toggle' || !parseRenameConflict(failure.error),
  );
  if (reportableFailures.length > 0) {
    const failureAction =
      action.kind === 'set_safety'
        ? 'safety'
        : action.kind === 'set_favorite'
          ? 'favorite'
          : action.kind === 'set_pin'
            ? 'pin'
            : action.kind === 'update_info'
              ? 'update'
              : action.kind;
    toast.error(formatBulkFailureMessage(reportableFailures, failureAction));
  }
  if (result.cancelled) {
    toast.info(formatBulkCancelledMessage(result));
  }
}

export function refreshInBackground(task: Promise<void>, label: string): void {
  void task.catch((error: unknown) => {
    console.error(`[FolderGridBulk] ${label} refresh failed:`, error);
  });
}

function receiptConflictsOrCoveredByListing(
  receiptPaths: string[],
  receiptIdentities: [string, string][],
  cachedIdentities: [string, string][],
  sortedFolders: ModFolder[],
): boolean {
  const cachedByPath = new Map(cachedIdentities);
  const identitiesByPath = new Map(receiptIdentities);
  const hasConflictingCachedIdentity = receiptPaths.some((path) => {
    const cachedIdentity = cachedByPath.get(path);
    return cachedIdentity !== undefined && cachedIdentity !== identitiesByPath.get(path);
  });
  const cachedPaths = new Set(sortedFolders.map((folder) => folder.path));
  const listingCoversReceipt = receiptPaths.every((path) => cachedPaths.has(path));
  return hasConflictingCachedIdentity || listingCoversReceipt;
}

export function shouldClearCompletedToggleReceipt(
  receipt: CompletedToggleReceipt,
  activeGameId: string | undefined,
  explorerQuery: WorkspaceExplorerQuery | null,
  selection: WorkspaceExplorerSelectionModel,
  sortedFolders: ModFolder[],
): boolean {
  const selectedPaths = selection.mode === 'explicit' ? [...selection.paths] : [];
  const receiptPaths = receipt.identities.map(([path]) => path);
  if (
    activeGameId !== receipt.gameId ||
    !explorerQuery ||
    receipt.queryKey !== JSON.stringify(explorerQuery) ||
    selection.mode !== 'explicit'
  ) {
    return true;
  }

  const cachedIdentities = sortedFolders.flatMap((folder) =>
    folder.filesystem_identity
      ? [[folder.path, folder.filesystem_identity] as [string, string]]
      : [],
  );
  const sourceSelectionMatches = samePathSet(selectedPaths, receipt.sourcePaths);
  const rewrittenSelectionMatches = samePathSet(selectedPaths, receiptPaths);
  return (
    receiptConflictsOrCoveredByListing(
      receiptPaths,
      receipt.identities,
      cachedIdentities,
      sortedFolders,
    ) ||
    (!sourceSelectionMatches && !rewrittenSelectionMatches)
  );
}

export function buildToggleExecutionSnapshot(params: {
  action: Extract<WorkspaceExplorerBulkAction, { kind: 'toggle' }>;
  activeGameId: string | undefined;
  explorerQuery: WorkspaceExplorerQuery | null;
  listingRevision: string | null;
  selection: WorkspaceExplorerSelectionModel;
  sortedFolders: ModFolder[];
  receipt: CompletedToggleReceipt | null;
  intentRevision: number;
}): { snapshot: ToggleExecutionSnapshot | null; clearReceipt: boolean } {
  const {
    action,
    activeGameId,
    explorerQuery,
    listingRevision,
    selection,
    sortedFolders,
    receipt,
    intentRevision,
  } = params;

  const cachedIdentities = sortedFolders.flatMap((folder) =>
    folder.filesystem_identity
      ? [[folder.path, folder.filesystem_identity] as [string, string]]
      : [],
  );
  const selectedPaths = selection.mode === 'explicit' ? Array.from(selection.paths) : null;
  const selectedPathSet = selectedPaths ? new Set(selectedPaths) : null;
  const receiptMatches =
    Boolean(selectedPaths && selectedPathSet && receipt && activeGameId && explorerQuery) &&
    receipt!.gameId === activeGameId &&
    receipt!.queryKey === JSON.stringify(explorerQuery) &&
    receipt!.identities.length === selectedPaths!.length &&
    receipt!.identities.every(([path]) => selectedPathSet!.has(path));

  let useCommittedIdentities = false;
  let clearReceipt = false;
  let expectedIdentities = cachedIdentities;
  if (receiptMatches) {
    if (
      receiptConflictsOrCoveredByListing(
        selectedPaths!,
        receipt!.identities,
        cachedIdentities,
        sortedFolders,
      )
    ) {
      clearReceipt = true;
    } else {
      useCommittedIdentities = true;
      expectedIdentities = receipt!.identities;
    }
  } else {
    clearReceipt = true;
  }

  let snapshotSelection: WorkspaceExplorerSelectionInput;
  let snapshotListingRevision: string;
  if (useCommittedIdentities && receipt && explorerQuery && activeGameId && selectedPaths) {
    snapshotSelection = {
      query: explorerQuery,
      listing_revision: receipt.listingRevision,
      selection: { mode: 'explicit', paths: selectedPaths },
    };
    snapshotListingRevision = receipt.listingRevision;
  } else if (activeGameId && explorerQuery && listingRevision) {
    snapshotSelection = toWorkspaceExplorerSelectionInput(
      selection,
      explorerQuery,
      listingRevision,
    );
    snapshotListingRevision = listingRevision;
  } else {
    return { snapshot: null, clearReceipt };
  }

  return {
    clearReceipt,
    snapshot: {
      action,
      execution: { gameId: activeGameId, selection: snapshotSelection, intentRevision },
      overlayPaths:
        selection.mode === 'explicit'
          ? [...selection.paths]
          : sortedFolders
              .map((folder) => folder.path)
              .filter((path) => !selection.excludedPaths.has(path)),
      selectionIdentity: selection,
      listingRevision: snapshotListingRevision,
      expectedIdentities,
      ...(useCommittedIdentities ? { useCommittedIdentities: true } : {}),
    },
  };
}
