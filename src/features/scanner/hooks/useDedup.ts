/**
 * React hooks for Epic 9: Duplicate Scanner.
 * Provides dedup query keys plus report and resolution hooks.
 */

import { formatAppError } from '../../../shared/lib/appError';
import { formatBytes } from '@/shared/lib/utils/formatters';
import { useQuery, useMutation, useQueryClient } from '@tanstack/react-query';
import i18next from 'i18next';
import { Channel } from '@tauri-apps/api/core';
import { commands } from '../../../shared/api/tauri/bindings';
import { toast } from '@/shared/ui/toast';
import type {
  DupGroupInspection,
  DupInternalAssetGroup,
  DupMemberContext,
  DupScanEvent,
  DupScanReport,
  ResolutionRequest,
} from '@/entities/workspace';
import { publishRuntimeDescriptor } from '@/shared/lib/queryRefresh';
import { buildRuntimeMutationDescriptor } from '@/features/workspace-runtime/@x/scanner';
import { publishQueryScopes } from '@/shared/lib/queryRefresh';
import { useDedupScanStore } from '../stores/useDedupScanStore';

/**
 * Query key factory for dedup cache management.
 * Ensures proper cache invalidation and refetch coordination.
 */
const dedupKeys = {
  all: ['dedup'] as const,
  report: (gameId: string) => [...dedupKeys.all, 'report', gameId] as const,
  ignored: (gameId: string) => [...dedupKeys.all, 'ignored', gameId] as const,
  contexts: (gameId: string) => [...dedupKeys.all, 'contexts', gameId] as const,
  internalAssets: (gameId: string) => [...dedupKeys.all, 'internal-assets', gameId] as const,
  inspection: (gameId: string, groupId: string) =>
    [...dedupKeys.all, 'inspection', gameId, groupId] as const,
  events: () => [...dedupKeys.all, 'events'] as const,
};

/**
 * Fetch collection usage contexts per mod folder for a game.
 */
export function useDedupMemberContexts(gameId: string) {
  return useQuery<DupMemberContext[]>({
    queryKey: dedupKeys.contexts(gameId),
    queryFn: () => commands.dupScanGetMemberContexts(gameId),
    staleTime: 30_000,
    enabled: gameId.length > 0,
  });
}

/**
 * Inspect file-level differences and hardlink capability for a duplicate group.
 */
export function useInspectDuplicateGroup(gameId: string, groupId: string | null) {
  return useQuery<DupGroupInspection>({
    queryKey: dedupKeys.inspection(gameId, groupId ?? ''),
    queryFn: () => commands.dupInspectGroup(gameId, groupId!),
    staleTime: 15_000,
    enabled: gameId.length > 0 && Boolean(groupId),
  });
}

/**
 * Fetch detailed list of ignored (whitelisted) duplicate pairs.
 */
export function useIgnoredPairs(gameId: string) {
  return useQuery({
    queryKey: dedupKeys.ignored(gameId),
    queryFn: () => commands.getIgnoredPairs(gameId),
    staleTime: 60_000,
    enabled: !!gameId,
  });
}

/**
 * Remove a pair from the duplicate whitelist (recover it).
 */
export function useRemoveIgnoredPair() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: (entryId: string) => commands.removeIgnoredPair(entryId),
    onSuccess: async (_, _entryId) => {
      await publishQueryScopes(queryClient, ['dedupAll']);
      toast.success(i18next.t('scanner:dedup.toast.recover_success'));
    },
    onError: (error) => {
      toast.error(
        i18next.t('scanner:dedup.toast.recover_failed', { error: formatAppError(error) }),
      );
    },
  });
}

/**
 * Fetch the last completed duplicate scan report.
 * Returns null if no scan has completed yet.
 *
 * Covers: Epic 9 report retrieval
 */
export function useDedupReport(gameId: string) {
  return useQuery<DupScanReport | null>({
    queryKey: dedupKeys.report(gameId),
    queryFn: () => commands.dupScanGetReport(gameId),
    staleTime: 30_000, // Report valid for 30 seconds
    refetchOnWindowFocus: false,
    enabled: gameId.length > 0,
  });
}

/**
 * Start a duplicate scan with real-time progress streaming.
 * Emits DupScanEvent variants as scan progresses.
 *
 * Invalidates the report cache after scan completes.
 *
 * Covers: Epic 9 scan initiation
 */
export function useStartDedupScan() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: async (params: {
      gameId: string;
      modsRoot: string;
      silent?: boolean;
      onEvent?: (event: DupScanEvent) => void;
    }) => {
      const store = useDedupScanStore.getState();
      const session = store.startScan(params.gameId);
      if (!session) throw new Error('Duplicate scan already running');
      const channel = new Channel<DupScanEvent>();
      channel.onmessage = (message) => {
        if (!store.applyEvent(session, message)) return;
        params.onEvent?.(message);
        if (message.event === 'finished') {
          void publishQueryScopes(queryClient, ['dedupReport', 'dashboard']);
        } else if (message.event === 'cancelled') {
          if (!params.silent) toast.info(i18next.t('scanner:dedup.toast.scan_cancelled'));
        } else if (message.event === 'failed') {
          if (!params.silent) {
            toast.error(
              i18next.t('scanner:dedup.toast.scan_failed', { error: message.data.message }),
            );
          }
        }
      };

      try {
        return await commands.dupScanStart(params.gameId, params.modsRoot, channel);
      } catch (error) {
        store.stopScan(session);
        throw error;
      }
    },

    onError: (error, params) => {
      if (!params.silent) {
        toast.error(i18next.t('scanner:dedup.toast.scan_failed', { error: formatAppError(error) }));
      }
    },
  });
}

/**
 * Cancel the currently running duplicate scan.
 * Safe to call if no scan is running.
 *
 * Covers: Epic 9 scan cancellation
 */
export function useCancelDedupScan() {
  return useMutation({
    mutationFn: () => commands.dupScanCancel(),

    onError: (error) => {
      toast.error(i18next.t('scanner:dedup.toast.cancel_failed', { error: formatAppError(error) }));
    },
  });
}

/**
 * Resolve duplicate groups with batch actions.
 * Executes delete/keep/whitelist operations and updates folder/trash caches.
 *
 * Critical invalidation:
 * - folderKeys.all: Folders may have been deleted
 * - trashKeys.all: New items may be in trash
 * - dedupKeys.all: Report is stale after resolution
 *
 * Covers: Epic 9 resolution execution
 */
export function useResolveDuplicates() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: (params: { requests: ResolutionRequest[]; gameId: string }) =>
      commands.dupResolveBatch(params.requests, params.gameId),

    onSuccess: async (summary) => {
      await publishQueryScopes(queryClient, ['folderStructure', 'trash', 'dedupAll']);
      void publishRuntimeDescriptor(
        queryClient,
        buildRuntimeMutationDescriptor('scannerConflictState'),
        'active',
      );
      await publishQueryScopes(queryClient, ['conflicts']);

      // Show resolution summary
      if (summary.failed === 0) {
        toast.success(
          i18next.t('scanner:dedup.toast.resolve_success', {
            successful: summary.successful,
            total: summary.total,
          }),
        );
      } else {
        toast.warning(
          i18next.t('scanner:dedup.toast.resolve_warning', {
            successful: summary.successful,
            total: summary.total,
            failed: summary.failed,
          }),
        );
      }
    },

    onError: (error) => {
      toast.error(
        i18next.t('scanner:dedup.toast.resolve_failed', { error: formatAppError(error) }),
      );
    },
  });
}

/**
 * Recover all ignored duplicate pairs cleanly.
 */
export function useRecoverAllIgnoredPairs() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: async (entryIds: string[]) => {
      const results = await Promise.allSettled(
        entryIds.map((id) => commands.removeIgnoredPair(id)),
      );
      const failures = results.filter(
        (result): result is PromiseRejectedResult => result.status === 'rejected',
      );
      const recovered = results.length - failures.length;
      if (failures.length > 0 && recovered === 0) throw failures[0]?.reason;
      if (failures.length > 0) {
        toast.warning(
          i18next.t('scanner:dedup.toast.recover_failed', {
            error: `${failures.length}/${results.length}: ${formatAppError(failures[0]?.reason)}`,
          }),
        );
      }
      return recovered;
    },
    // Some pairs may already be removed even when others failed, so always refresh.
    onSettled: async () => {
      await publishQueryScopes(queryClient, ['dedupAll']);
    },
    onSuccess: (count) => {
      toast.success(i18next.t('scanner:ignored_pairs.recover_all_success', { count }));
    },
    onError: (error) => {
      toast.error(
        i18next.t('scanner:dedup.toast.recover_failed', { error: formatAppError(error) }),
      );
    },
  });
}

/**
 * Scan for heavy duplicate assets nested inside the same mod folder (e.g. variant packs).
 */
export function useInternalAssetDuplicates(gameId: string, enabled = false) {
  return useQuery<DupInternalAssetGroup[]>({
    queryKey: dedupKeys.internalAssets(gameId),
    queryFn: () => commands.dupScanInternalAssets(gameId),
    staleTime: 60_000,
    refetchOnWindowFocus: false,
    enabled: gameId.length > 0 && enabled,
  });
}

/**
 * Hardlink duplicate asset files inside one mod folder onto a canonical keeper.
 */
export function useHardlinkInternalAsset() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: (params: {
      gameId: string;
      keeperPath: string;
      duplicatePaths: string[];
      savedBytes?: number;
    }) =>
      commands.dupHardlinkInternalAsset(params.gameId, params.keeperPath, params.duplicatePaths),
    onSuccess: async (linkedCount, params) => {
      await publishQueryScopes(queryClient, ['dedupAll', 'folderStructure', 'dashboard']);
      toast.success(
        i18next.t('scanner:internal_assets.hardlink_success', {
          count: linkedCount,
          size: formatBytes(params.savedBytes ?? 0),
        }),
      );
    },
    onError: (error) => {
      toast.error(
        i18next.t('scanner:internal_assets.hardlink_failed', { error: formatAppError(error) }),
      );
    },
  });
}
