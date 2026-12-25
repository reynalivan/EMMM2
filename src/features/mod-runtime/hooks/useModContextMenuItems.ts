import { useQuery } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import { commands } from '@/shared/api/tauri/bindings';
import type { ExternalCodeEditor } from '@/shared/api/tauri/bindings.gen';
import { useActiveGame } from '@/entities/game';
import { useSettings } from '@/entities/settings';
import type { ModFolder } from '@/entities/game-object';
import type { WorkspaceExplorerNode } from '@/entities/workspace';
import { isSafeExternalHttpUrl } from '@/shared/lib/externalUrl';
import { openModStudioModal } from '@/features/mod-studio/@x/mod-runtime';
import { formatAppError } from '@/shared/lib/appError';
import { toast } from '@/shared/ui/toast';
import {
  buildModContextMenuItems,
  type ModContextMenuActionHandlers,
  type ModContextMenuItemConfig as ContextMenuItemConfig,
} from '../actions/modContextMenuPolicy';

export interface UseModContextMenuItemsProps {
  folder: WorkspaceExplorerNode;
  onRename: () => void;
  onDelete: () => void;
  onToggleEnabled: () => void;
  onToggleFavorite: () => void;
  onEnableOnlyThis?: () => void;
  onToggleSafe?: () => void;
  onOpenMoveDialog?: (folder: ModFolder) => void;
  onNavigateModPack?: (folderName: string) => void;
  onSyncWithDb?: () => void;
  onOpenExplorer?: () => void;
  onOpenCodeEditor?: (editor: ExternalCodeEditor) => void;
  onInspectConflicts?: () => void;
  onPasteThumbnail?: () => void;
  onImportThumbnail?: () => void;
}

export function useModContextMenuItems({
  folder,
  onRename,
  onDelete,
  onToggleEnabled,
  onToggleFavorite,
  onEnableOnlyThis,
  onToggleSafe,
  onOpenMoveDialog,
  onNavigateModPack,
  onSyncWithDb,
  onOpenExplorer,
  onOpenCodeEditor,
  onInspectConflicts,
  onPasteThumbnail,
  onImportThumbnail,
}: UseModContextMenuItemsProps): ContextMenuItemConfig[] {
  const { t } = useTranslation(['grid']);
  const { activeGame } = useActiveGame();
  const { settings } = useSettings();
  const activeGameId = activeGame?.id ?? null;
  const supportsGlossySkin =
    activeGame?.game_type === 0 ||
    activeGame?.game_type === 1 ||
    activeGame?.game_type === 3 ||
    activeGame?.game_type === 5;
  const modCustomTools = (settings?.external_tools?.custom_tools ?? []).filter(
    (tool) => tool.scope === 'mod',
  );
  const { data: gbLink } = useQuery({
    queryKey: ['discover-mod-link', activeGameId, folder.id ?? null, folder.path],
    queryFn: () => commands.discoverGetModLink(activeGameId!, folder.id ?? null, folder.path),
    enabled:
      Boolean(activeGameId) &&
      folder.capabilities.can_open_in_explorer &&
      typeof commands.discoverGetModLink === 'function',
    staleTime: 5 * 60_000,
    retry: false,
  });
  const safeSourceUrl =
    gbLink?.profile_url && isSafeExternalHttpUrl(gbLink.profile_url) ? gbLink.profile_url : null;
  const { data: detectedCodeEditors = [] } = useQuery({
    queryKey: ['external-code-editors'],
    queryFn: () => commands.detectExternalCodeEditors(),
    enabled: Boolean(onOpenCodeEditor) && folder.capabilities.can_open_in_explorer,
    staleTime: 5 * 60_000,
  });
  const handlers: ModContextMenuActionHandlers = {
    openExplorer: onOpenExplorer,
    openSourceUrl: safeSourceUrl
      ? () => {
          void commands.browserOpenExternally(safeSourceUrl).catch((error) => {
            toast.error(t('context.open_source_url_failed', { error: formatAppError(error) }));
          });
        }
      : undefined,
    detectedCodeEditors,
    openCodeEditor: onOpenCodeEditor,
    inspectConflicts: onInspectConflicts,
    customTools: modCustomTools,
    onRunCustomTool:
      activeGameId && modCustomTools.length > 0
        ? (toolId) => {
            void commands
              .runCustomExternalTool(activeGameId, toolId, folder.path)
              .then((res) => {
                toast.info(
                  t('context.run_tool_started', {
                    name: res.tool_name,
                    defaultValue: `Started ${res.tool_name}`,
                  }),
                );
              })
              .catch((error) => {
                toast.error(
                  t('context.run_tool_failed', {
                    error: formatAppError(error),
                    defaultValue: `Failed to start tool: ${formatAppError(error)}`,
                  }),
                );
              });
          }
        : undefined,
    rename: onRename,
    toggleEnabled: onToggleEnabled,
    enableOnlyThis: onEnableOnlyThis,
    toggleFavorite: onToggleFavorite,
    pasteThumbnail: onPasteThumbnail,
    importThumbnail: onImportThumbnail,
    openGlossySkin:
      activeGameId && supportsGlossySkin
        ? () =>
            openModStudioModal({
              gameId: activeGameId,
              folderPath: folder.path,
              folderName: folder.folder_name,
            })
        : undefined,
    toggleSafe: onToggleSafe,
    moveToObject: onOpenMoveDialog ? () => onOpenMoveDialog(folder) : undefined,
    navigateModPack: onNavigateModPack ? () => onNavigateModPack(folder.folder_name) : undefined,
    syncWithDb: onSyncWithDb,
    delete: onDelete,
  };

  return buildModContextMenuItems(t, folder, handlers);
}
