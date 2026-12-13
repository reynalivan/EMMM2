import { toast } from '@/shared/ui/toast';
import type { WorkspaceNode, WorkspaceSwitchResult } from '@/entities/workspace';
import type { ModFolder } from '@/entities/game-object';
import { identityPathKey } from '@/shared/lib/pathKey';
import { formatBulkSuccessMessage } from '@/shared/lib/hooks/bulkToastMessages';
import { isWorkspaceGameCurrent, isWorkspaceObjectNode } from './workspaceSwitchOps';

export function dialogFolder(
  path: string,
  name?: string,
  id: string | null = null,
  physicalIdentity?: string | null,
): Pick<ModFolder, 'id' | 'path' | 'name' | 'filesystem_identity'> {
  const segments = path.replace(/\\/g, '/').split('/').filter(Boolean);
  const fallbackName = segments[segments.length - 1] ?? path;
  return {
    id,
    path,
    name: name ?? fallbackName,
    ...(physicalIdentity ? { filesystem_identity: physicalIdentity } : {}),
  };
}

const FOLDER_SUCCESS_TOAST_SETTLE_MS = 500;

export interface PendingFolderSuccessToast {
  gameId: string;
  changes: Map<string, { path: string; enabled: boolean }>;
  timer: ReturnType<typeof setTimeout>;
}

let pendingFolderSuccessToast: PendingFolderSuccessToast | null = null;

export function showFolderDiskCommitToast(
  gameId: string,
  result: WorkspaceSwitchResult,
  enabled: boolean,
  notify = true,
) {
  if (
    !notify ||
    result.status !== 'applied' ||
    typeof result.disk_revision !== 'number' ||
    !result.primary_path
  ) {
    return;
  }

  if (pendingFolderSuccessToast && pendingFolderSuccessToast.gameId !== gameId) {
    clearTimeout(pendingFolderSuccessToast.timer);
    pendingFolderSuccessToast = null;
  }
  const changes =
    pendingFolderSuccessToast?.changes ?? new Map<string, { path: string; enabled: boolean }>();
  changes.set(identityPathKey(result.primary_path) ?? result.primary_path, {
    path: result.primary_path,
    enabled,
  });
  if (pendingFolderSuccessToast) {
    clearTimeout(pendingFolderSuccessToast.timer);
  }
  const timer = setTimeout(() => {
    if (pendingFolderSuccessToast?.timer !== timer) return;
    pendingFolderSuccessToast = null;
    if (!isWorkspaceGameCurrent(gameId)) return;

    const committed = [...changes.values()];
    const action = committed.every((change) => change.enabled)
      ? 'enabled'
      : committed.every((change) => !change.enabled)
        ? 'disabled'
        : 'updated';
    toast.success(
      formatBulkSuccessMessage(
        committed.map((change) => change.path),
        action,
      ),
    );
  }, FOLDER_SUCCESS_TOAST_SETTLE_MS);
  pendingFolderSuccessToast = { gameId, changes, timer };
}

export function withLatestFolderPath(node: WorkspaceNode, latestNode: WorkspaceNode | undefined) {
  if (
    !isWorkspaceObjectNode(node) &&
    latestNode &&
    !isWorkspaceObjectNode(latestNode) &&
    node.filesystem_identity !== latestNode.filesystem_identity
  )
    return node;
  if (isWorkspaceObjectNode(node) || !latestNode || isWorkspaceObjectNode(latestNode)) {
    return node;
  }
  return { ...node, path: latestNode.path };
}
