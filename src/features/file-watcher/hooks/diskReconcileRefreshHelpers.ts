import { QueryClient } from '@tanstack/react-query';
import i18next from 'i18next';
import { useAppStore } from '@/app/store';
import type { GameConfig } from '@/entities/game';
import { thumbnailKeys } from '@/entities/mod';
import type { DiskReconcileReason, DiskReconcileResult } from '@/shared/api/tauri/bindings';
import { canonicalPathKey, identityPathKey, pathStartsWith } from '@/shared/lib/pathKey';
import { publishRuntimeDescriptor } from '@/shared/lib/queryRefresh';
import { publishDiskReconcileRefresh } from '../utils/reconcileRefresh';
import {
  buildDiskReconcilePathRewrites,
  clearStaleSelections,
  isPreviewAffected,
} from '../utils/reconcileSelection';
import { maybeShowExternalChangeToast } from '../utils/reconcileToast';
import { toast } from '@/shared/ui/toast';
import {
  applyWorkspacePathRewrites,
  buildRuntimeMutationDescriptor,
  formatCollectionReferenceImpact,
  openRenameConfirmationDialog,
  workspaceKeys,
} from '@/features/workspace-runtime/@x/file-watcher';
import { reconcileModViewerExternalReviews } from '@/features/mod-runtime/@x/file-watcher';
import { joinModPath } from '../utils/pathUtils';

export const AUTO_OPEN_REPORT_MAX_GAMES = 32;
export const RECONCILE_WARNING_DEDUPE_MS = 30_000;
export const autoOpenedRenameReportByGame = new Map<string, string>();
export const lastReconcileWarningByGame = new Map<string, { key: string; at: number }>();

export function setBoundedMapEntry<K, V>(map: Map<K, V>, key: K, value: V, maxEntries: number) {
  if (map.has(key)) {
    map.delete(key);
  }
  while (map.size >= maxEntries) {
    const oldestKey = map.keys().next().value as K | undefined;
    if (oldestKey === undefined) {
      break;
    }
    map.delete(oldestKey);
  }
  map.set(key, value);
}

export function maybeShowReconcileWarning(result: DiskReconcileResult) {
  const warning =
    result.warnings.find((entry) => entry.kind === 'AuthorityPending') ??
    result.warnings.find((entry) => entry.kind === 'RuntimeEffectsPending');
  if (!warning) {
    lastReconcileWarningByGame.delete(result.game_id);
    return;
  }

  const now = Date.now();
  const warningKey = `${warning.kind}:${warning.message}`;
  const previous = lastReconcileWarningByGame.get(result.game_id);
  if (previous?.key === warningKey && now - previous.at < RECONCILE_WARNING_DEDUPE_MS) {
    return;
  }

  setBoundedMapEntry(
    lastReconcileWarningByGame,
    result.game_id,
    { key: warningKey, at: now },
    AUTO_OPEN_REPORT_MAX_GAMES,
  );
  const authorityPending = warning.kind === 'AuthorityPending';
  const fallback = authorityPending
    ? 'Disk changes were applied, but indexing validation is still pending.'
    : 'Disk changes were applied, but runtime refresh is still pending.';
  toast.warning(
    i18next.t(
      authorityPending
        ? 'common:reconcile.authority_pending'
        : 'common:reconcile.runtime_effects_pending',
      {
        defaultValue: fallback,
      },
    ) || fallback,
  );
}

export interface DiskReconcileRefreshContext {
  gameId: string;
  modsPathKey: string;
  generation: number;
}

export interface QueuedDiskReconcileRefresh extends DiskReconcileRefreshContext {
  reason: DiskReconcileReason;
  forceFull: boolean;
}

export function refreshContextFor(
  activeGame: GameConfig | null,
  generation: number,
): DiskReconcileRefreshContext | null {
  if (!activeGame?.id) {
    return null;
  }

  const modsPathKey = canonicalPathKey(activeGame.mod_path);
  if (!modsPathKey) {
    return null;
  }

  return { gameId: activeGame.id, modsPathKey, generation };
}

export function isSameRefreshContext(
  left: DiskReconcileRefreshContext | null,
  right: DiskReconcileRefreshContext | null,
): boolean {
  return (
    left !== null &&
    right !== null &&
    left.gameId === right.gameId &&
    left.modsPathKey === right.modsPathKey &&
    left.generation === right.generation
  );
}

export function isSameRefreshTarget(
  left: DiskReconcileRefreshContext | null,
  right: DiskReconcileRefreshContext | null,
): boolean {
  return (
    left !== null &&
    right !== null &&
    left.gameId === right.gameId &&
    left.modsPathKey === right.modsPathKey
  );
}

export function pathsAreRelated(left: string, right: string): boolean {
  const leftKey = identityPathKey(left);
  const rightKey = identityPathKey(right);
  if (!leftKey || !rightKey) {
    return false;
  }

  return pathStartsWith(leftKey, rightKey) || pathStartsWith(rightKey, leftKey);
}

export function affectedModHealthRoots(
  result: DiskReconcileResult,
  modsPath: string | null | undefined,
): string[] {
  const roots = new Set<string>();
  const add = (relativePath: string) => {
    if (!relativePath.trim()) {
      return;
    }
    roots.add(relativePath);
    if (modsPath) {
      roots.add(joinModPath(modsPath, relativePath));
    }
  };

  result.changed_roots.forEach(add);
  result.thumbnail_roots.forEach(add);
  result.cleared_selection_paths.forEach(add);
  result.path_updates.forEach((update) => {
    add(update.from);
    add(update.to);
  });
  return [...roots];
}

export function invalidateAffectedModHealthReports(
  queryClient: QueryClient,
  result: DiskReconcileResult,
  modsPath: string | null | undefined,
): void {
  const hasModsPathContext = Boolean(canonicalPathKey(modsPath));
  const roots = affectedModHealthRoots(result, modsPath);
  void queryClient.invalidateQueries({
    predicate: (query) => {
      const [domain, kind, gameId, folderPath] = query.queryKey;
      if (domain !== 'mod-health' || kind !== 'report' || gameId !== result.game_id) {
        return false;
      }
      if (result.scan_scope === 'Full') {
        return true;
      }
      if (typeof folderPath !== 'string') {
        return true;
      }
      if (!hasModsPathContext && roots.length > 0) {
        return true;
      }
      if (roots.length === 0) {
        return result.scan_scope !== 'None';
      }
      return roots.some((root) => pathsAreRelated(root, folderPath));
    },
    refetchType: 'active',
  });
}

export function invalidateAffectedThumbnails(
  queryClient: QueryClient,
  result: DiskReconcileResult,
  modsPath: string | null | undefined,
): void {
  if (result.thumbnail_roots.length === 0) {
    return;
  }
  const hasModsPathContext = Boolean(canonicalPathKey(modsPath));
  if (result.scan_scope === 'Full' || !hasModsPathContext || !modsPath) {
    void queryClient.invalidateQueries({
      queryKey: thumbnailKeys.all,
      refetchType: 'active',
    });
    return;
  }
  const roots = result.thumbnail_roots
    .filter((root) => root.trim().length > 0)
    .map((root) => joinModPath(modsPath, root));
  if (roots.length === 0) {
    return;
  }
  void queryClient.invalidateQueries({
    predicate: (query) => {
      const [domain, folderPath, gameId] = query.queryKey;
      if (domain !== 'thumbnails') {
        return false;
      }
      if (typeof gameId === 'string' && gameId !== result.game_id) {
        return false;
      }
      if (typeof folderPath !== 'string') {
        return true;
      }
      return roots.some((root) => pathsAreRelated(root, folderPath));
    },
    refetchType: 'active',
  });
}

export function applyDiskReconcileResult(
  result: DiskReconcileResult,
  queryClient: QueryClient,
  activeGame: GameConfig | null,
  presentRepairDialogs = true,
  modsPathForHealth = activeGame?.mod_path,
): boolean {
  // Disk Reconcile owns filesystem truth and global runtime refresh for disk-backed changes.
  const appStore = useAppStore.getState();
  const previousRevision = appStore.diskReconcileByGame[result.game_id]?.revision ?? 0;
  if (!appStore.applyFolderConflictReconcileResult(result)) {
    return false;
  }
  const appliesToActiveGame = activeGame?.id === result.game_id;

  if (result.status === 'SourceUnavailable') {
    appStore.setRenameConfirmations(result.game_id, []);
    appStore.setDiskSourceUnavailable(
      result.game_id,
      result.error_message ?? 'Mods folder is unavailable',
    );
    return true;
  }

  invalidateAffectedModHealthReports(queryClient, result, modsPathForHealth);

  if (appliesToActiveGame) {
    maybeShowReconcileWarning(result);
  }

  if (result.status === 'NeedsRenameConfirmation') {
    appStore.setDiskSourceUnavailable(result.game_id, null);
    appStore.setRenameConfirmations(result.game_id, result.rename_confirmations);
    const reportKey = result.rename_confirmations
      .map(
        (group) =>
          `${group.group_id}:${group.previous_paths.slice().sort().join(',')}:${group.current_paths.slice().sort().join(',')}`,
      )
      .sort()
      .join('|');
    if (
      presentRepairDialogs &&
      activeGame?.id === result.game_id &&
      autoOpenedRenameReportByGame.get(result.game_id) !== reportKey
    ) {
      setBoundedMapEntry(
        autoOpenedRenameReportByGame,
        result.game_id,
        reportKey,
        AUTO_OPEN_REPORT_MAX_GAMES,
      );
      openRenameConfirmationDialog();
    }
    return true;
  }

  appStore.setDiskSourceUnavailable(result.game_id, null);
  appStore.setRenameConfirmations(result.game_id, []);
  autoOpenedRenameReportByGame.delete(result.game_id);
  appStore.setDiskReconcileTimestamp(result.game_id, Date.now());
  if (!appliesToActiveGame) {
    return true;
  }
  if (result.scan_scope === 'None' && result.reconcile_revision > previousRevision) {
    void publishRuntimeDescriptor(
      queryClient,
      buildRuntimeMutationDescriptor([
        'objectStructure',
        'folderMetadataPreview',
        'thumbnailOnly',
        'collectionsCatalog',
        'dashboardKeybindings',
        'conflictsOnly',
      ]),
      'active',
    );
  }
  if (result.reason === 'StartupBoot') {
    void queryClient.invalidateQueries({
      queryKey: workspaceKeys.all,
      refetchType: 'active',
    });
  }
  applyWorkspacePathRewrites(buildDiskReconcilePathRewrites(result, activeGame), 'disk_reconcile');
  clearStaleSelections(result, activeGame);
  publishDiskReconcileRefresh(queryClient, result, isPreviewAffected(result, activeGame));
  invalidateAffectedThumbnails(queryClient, result, activeGame?.mod_path);
  void reconcileModViewerExternalReviews(
    result,
    queryClient,
    activeGame?.mod_path,
    formatCollectionReferenceImpact(result.collection_reference_impact),
  );

  maybeShowExternalChangeToast(result);
  return true;
}
