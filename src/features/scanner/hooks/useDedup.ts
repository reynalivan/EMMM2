/**
 * React hooks for Epic 9: Duplicate Scanner.
 * Provides dedup query keys plus report and resolution hooks.
 */

import { formatAppError } from '../../../shared/lib/appError';
import { useQuery, useMutation, useQueryClient } from '@tanstack/react-query';
import i18next from 'i18next';
import { Channel } from '@tauri-apps/api/core';
import { commands } from '../../../shared/api/tauri/bindings';
import { toast } from '@/shared/ui/toast';
import type { DupScanReport, ResolutionRequest, DupScanEvent } from '@/entities/workspace';
import { publishRuntimeDescriptor } from '@/shared/lib/queryRefresh';
import { buildRuntimeMutationDescriptor } from '@/features/workspace-runtime/@x/scanner';
import { publishQueryScopes } from '@/shared/lib/queryRefresh';
import { useDedupScanStore } from '../stores/useDedupScanStore';

/**
 * Query key factory for dedup cache management.
 * Ensures proper cache invalidation and refetch coordination.
 */
export const dedupKeys = {
  all: ['dedup'] as const,
  report: (gameId: string) => [...dedupKeys.all, 'report', gameId] as const,
  ignored: (gameId: string) => [...dedupKeys.all, 'ignored', gameId] as const,
  events: () => [...dedupKeys.all, 'events'] as const,
};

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
