import type { QueryClient } from '@tanstack/react-query';
import { thumbnailKeys } from '@/entities/mod';
import { canonicalPathKey } from '@/shared/lib/pathKey';
import { publishQueryInvalidations } from '@/shared/lib/queryRefresh';
import { dispatchWorkspaceRuntimeEvent } from '../state/workspaceStoreBridge';
import type { RuntimeEffectDescriptor } from '../../../shared/lib/runtimeEffects';
import { applyWorkspacePathRewrites } from './workspaceViewModelRewrite';

export function migrateThumbnailQueries(
  queryClient: QueryClient,
  rewrites: RuntimeEffectDescriptor['rewrites'],
): void {
  if (typeof queryClient.getQueriesData !== 'function') {
    return;
  }
  for (const { oldPath, newPath } of rewrites) {
    const oldCanonical = canonicalPathKey(oldPath);
    const newCanonical = canonicalPathKey(newPath);
    if (!oldCanonical || !newCanonical || oldCanonical === newCanonical) {
      continue;
    }

    const oldEntries = queryClient.getQueriesData<string | null>({
      queryKey: thumbnailKeys.folder(oldPath),
    });
    for (const [oldKey, data] of oldEntries) {
      if (data === undefined) continue;
      const gameId = typeof oldKey[2] === 'string' ? oldKey[2] : undefined;
      const newKey = thumbnailKeys.folder(newPath, gameId);
      if (queryClient.getQueryData(newKey) === undefined) {
        queryClient.setQueryData(newKey, data);
      }
      queryClient.removeQueries({ queryKey: oldKey, exact: true });
    }
  }
}

export function applyRuntimeEffects(
  queryClient: QueryClient,
  descriptor: RuntimeEffectDescriptor,
): void {
  if (descriptor.rewrites.length > 0) {
    applyWorkspacePathRewrites(descriptor.rewrites, 'internal');
    migrateThumbnailQueries(queryClient, descriptor.rewrites);
  }

  if (descriptor.invalidatedPaths.length > 0) {
    dispatchWorkspaceRuntimeEvent({
      type: 'TARGETS_INVALIDATED',
      paths: descriptor.invalidatedPaths,
      resetExplorer: true,
    });
  }

  for (const thumbnailPath of descriptor.thumbnailPaths) {
    queryClient.removeQueries({ queryKey: thumbnailKeys.folder(thumbnailPath) });
  }

  for (const queryKey of descriptor.removedQueryKeys) {
    queryClient.removeQueries({ queryKey });
  }

  void publishQueryInvalidations(queryClient, descriptor.invalidatedQueryKeys, 'active');
}
