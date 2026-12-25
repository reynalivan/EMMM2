import type { WorkspaceObjectNode } from '@/entities/workspace';
import { isWorkspaceSwitchChecked } from '@/features/workspace-runtime';
import { buildWorkspaceObjectActionPolicy } from '@/features/workspace-runtime';
import type { ContextMenuTarget } from './ObjectContextMenu';

export function buildObjectContextMenuTarget(obj: WorkspaceObjectNode): ContextMenuTarget {
  return {
    id: obj.id,
    name: obj.name,
    folderPath: obj.folder_path,
    isEnabled: isWorkspaceSwitchChecked(obj),
    isPinned: obj.is_pinned,
    capabilities: obj.capabilities,
    actionPolicy: buildWorkspaceObjectActionPolicy(obj),
  };
}
