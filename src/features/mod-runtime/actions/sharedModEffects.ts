import type { QueryClient } from '@tanstack/react-query';
import { commands } from '../../../shared/api/tauri/bindings';
import { useAppStore } from '@/app/store';
import { toast } from '@/shared/ui/toast';
import type { ModFolder } from '@/entities/game-object';
import type { WorkspaceExplorerNode } from '@/entities/workspace';
import { applyRuntimePathInvalidationMutationResult } from '@/features/workspace-runtime/@x/mod-runtime';
import { notifyCommittedMutationSyncWarning } from '../../../shared/lib/committedMutationWarning';

export interface SharedModSwitchActions {
  setNodeEnabled: (
    node: WorkspaceExplorerNode,
    enabled: boolean,
    surface: 'folder_grid' | 'preview' | 'object_list' | 'collections',
  ) => Promise<string | null | undefined>;
}

export function hasIllegalCharacters(name: string): boolean {
  return /[\\/:*?"<>|]/.test(name);
}

export async function runSharedModActiveContextToggle(params: {
  activeGameId: string;
  folder: ModFolder;
  queryClient: QueryClient;
  switchSurface: 'folder_grid' | 'preview' | 'object_list' | 'collections';
  switchActions: SharedModSwitchActions;
  translate: (key: string, vars?: Record<string, unknown>) => string;
}): Promise<{ kind: 'complete' }> {
  const newPath = await params.switchActions.setNodeEnabled(
    params.folder as WorkspaceExplorerNode,
    false,
    params.switchSurface,
  );
  if (!newPath) {
    return { kind: 'complete' };
  }
  if (useAppStore.getState().activeGameId !== params.activeGameId) {
    return { kind: 'complete' };
  }

  const targetSafeStatus = !params.folder.is_safe;
  const safetyResult = await commands.toggleModSafe(params.activeGameId, newPath, targetSafeStatus);
  if (useAppStore.getState().activeGameId !== params.activeGameId) {
    return { kind: 'complete' };
  }
  notifyCommittedMutationSyncWarning(safetyResult);

  const store = useAppStore.getState();
  if (store.gridSelection?.has(params.folder.path) || store.gridSelection?.has(newPath)) {
    store.clearGridSelection();
  }

  toast.success(
    params.translate('objects:toasts.mark_safe_context', {
      context: targetSafeStatus
        ? params.translate('common:contexts.safe')
        : params.translate('common:contexts.unsafe'),
    }),
  );

  await applyRuntimePathInvalidationMutationResult(
    params.queryClient,
    [newPath],
    'workspaceStructure',
  );
  return { kind: 'complete' };
}
