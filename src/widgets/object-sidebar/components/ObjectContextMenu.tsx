import {
  ContextMenuItem,
  ContextMenuSeparator,
  ContextMenuSub,
} from '../../../shared/ui/components/ui/ContextMenu';
import {
  Edit,
  Trash2,
  FolderOpen,
  Pin,
  PinOff,
  RefreshCw,
  Move,
  ToggleLeft,
  ToggleRight,
  FolderX,
  CircleDot,
  Terminal,
} from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { commands } from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { getObjectSingleSelect, setObjectSingleSelect } from '@/shared/lib/singleSelectPreference';
import { toast } from '@/shared/ui/toast';
import type { CategoryDef } from '@/entities/game-object';
import type { WorkspaceCapabilities } from '@/entities/workspace';
import type { WorkspaceObjectActionPolicy } from '@/features/workspace-runtime';

export interface ContextMenuTarget {
  id: string;
  name: string;
  folderPath?: string | null;
  isEnabled: boolean;
  isPinned: boolean;
  capabilities: WorkspaceCapabilities;
  actionPolicy?: WorkspaceObjectActionPolicy;
}

interface ObjectContextMenuProps {
  item: ContextMenuTarget;
  activeGameId?: string | null;
  objectTools?: ReadonlyArray<{ id: string; name: string }>;
  isSyncing: boolean;
  categories: Pick<CategoryDef, 'name' | 'label'>[];
  onEditObject: (id: string) => void;
  onSyncWithDb: (id: string, name: string) => void;
  onDeleteObject: (id: string) => void;
  onPin: (id: string) => void;
  onMoveCategory: (id: string, category: string, type: 'object') => void;
  onRevealInExplorer?: (id: string) => void;
  onEnableObject?: (id: string) => void;
  onDisableObject?: (id: string) => void;
  onDisableObjectMods?: (id: string) => void;
}

export function ObjectContextMenu({
  item,
  activeGameId = null,
  objectTools = [],
  isSyncing,
  categories,
  onEditObject,
  onSyncWithDb,
  onDeleteObject,
  onPin,
  onMoveCategory,
  onRevealInExplorer,
  onEnableObject,
  onDisableObject,
  onDisableObjectMods,
}: ObjectContextMenuProps) {
  const { t } = useTranslation(['objects']);
  const singleSelectEnabled = getObjectSingleSelect(activeGameId, item.id);
  const actionPolicy = item.actionPolicy ?? {
    canEdit: item.capabilities.can_edit_metadata || item.capabilities.can_rename,
    canReveal: item.capabilities.can_reveal_in_explorer,
    canPin: item.capabilities.can_pin,
    canMoveCategory: item.capabilities.can_move_category,
    canSync: item.capabilities.can_sync,
    canDelete: item.capabilities.can_delete,
    canEnable: item.capabilities.can_toggle && !item.isEnabled,
    canDisable: item.capabilities.can_toggle && item.isEnabled,
  };

  return (
    <>
      {actionPolicy.canEdit ? (
        <ContextMenuItem icon={Edit} onClick={() => onEditObject(item.id)}>
          {t('context.edit_meta')}
        </ContextMenuItem>
      ) : null}
      {actionPolicy.canReveal && onRevealInExplorer ? (
        <ContextMenuItem icon={FolderOpen} onClick={() => onRevealInExplorer(item.id)}>
          {t('context.reveal_explorer')}
        </ContextMenuItem>
      ) : null}
      {actionPolicy.canPin ? (
        <ContextMenuItem icon={item.isPinned ? PinOff : Pin} onClick={() => onPin(item.id)}>
          {item.isPinned ? t('context.unpin') : t('context.pin_top')}
        </ContextMenuItem>
      ) : null}
      {actionPolicy.canDisable && onDisableObject ? (
        <ContextMenuItem icon={ToggleLeft} onClick={() => onDisableObject(item.id)}>
          {t('context.disable')}
        </ContextMenuItem>
      ) : null}
      {actionPolicy.canEnable && onEnableObject ? (
        <ContextMenuItem icon={ToggleRight} onClick={() => onEnableObject(item.id)}>
          {t('context.enable')}
        </ContextMenuItem>
      ) : null}
      {item.capabilities.can_toggle && onDisableObjectMods ? (
        <ContextMenuItem icon={FolderX} onClick={() => onDisableObjectMods(item.id)}>
          {t('context.disable_all_mods')}
        </ContextMenuItem>
      ) : null}
      {activeGameId ? (
        <ContextMenuItem
          icon={CircleDot}
          onClick={() => setObjectSingleSelect(activeGameId, item.id, !singleSelectEnabled)}
        >
          {singleSelectEnabled
            ? t('context.single_select_on', 'Single-Select: On')
            : t('context.single_select_off', 'Single-Select: Off')}
        </ContextMenuItem>
      ) : null}
      {activeGameId && objectTools.length > 0 && item.folderPath ? (
        <ContextMenuSub label={t('context.run_tool', 'Run Tool')} icon={Terminal}>
          {objectTools.map((tool) => (
            <ContextMenuItem
              key={tool.id}
              icon={Terminal}
              onClick={() => {
                const target = item.folderPath ?? null;
                void commands
                  .runCustomExternalTool(activeGameId, tool.id, target)
                  .then((res) =>
                    toast.info(
                      t('context.run_tool_started', {
                        name: res.tool_name,
                        defaultValue: `Started ${res.tool_name}`,
                      }),
                    ),
                  )
                  .catch((error) => toast.error(formatAppError(error)));
              }}
            >
              {tool.name}
            </ContextMenuItem>
          ))}
        </ContextMenuSub>
      ) : null}
      {actionPolicy.canMoveCategory ? (
        <ContextMenuSub label={t('context.move_category')} icon={Move}>
          {categories.map((cat) => (
            <ContextMenuItem
              key={cat.name}
              onClick={() => onMoveCategory(item.id, cat.name, 'object')}
            >
              {cat.label ?? cat.name}
            </ContextMenuItem>
          ))}
        </ContextMenuSub>
      ) : null}
      <ContextMenuSeparator />
      {actionPolicy.canSync ? (
        <ContextMenuItem
          icon={RefreshCw}
          onClick={() => onSyncWithDb(item.id, item.name)}
          disabled={isSyncing}
        >
          {isSyncing ? t('context.syncing') : t('context.sync_db')}
        </ContextMenuItem>
      ) : null}
      {actionPolicy.canDelete ? (
        <>
          <ContextMenuSeparator />
          <ContextMenuItem icon={Trash2} danger onClick={() => onDeleteObject(item.id)}>
            {t('context.delete_object')}
          </ContextMenuItem>
        </>
      ) : null}
    </>
  );
}
