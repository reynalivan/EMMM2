import { useCallback, type KeyboardEvent } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { open as openDialog } from '@tauri-apps/plugin-dialog';
import type { TFunction } from 'i18next';
import { useActiveGame } from '@/entities/game';
import type { WorkspaceExplorerNode } from '@/entities/workspace';
import { requestDiskReconcile } from '@/features/file-watcher';
import { formatAppError } from '@/shared/lib/appError';
import { isDemoMode } from '@/shared/lib/appMode';
import { isEditableKeyboardTarget } from '@/shared/lib/isEditableTarget';
import { toast } from '@/shared/ui/toast';

interface UseFolderGridShortcutsOptions {
  activePane: string;
  activeGameId: string | null;
  currentPath: string[];
  selectedCount: number;
  effectiveMutationsDisabled: boolean;
  focusedId: string | null;
  displayedFolders: readonly WorkspaceExplorerNode[];
  clearGridSelection: () => void;
  handleBulkDeleteRequest: () => void;
  handleImportFiles: (paths: string[]) => void | Promise<void>;
  handleToggleFolder: (folder: WorkspaceExplorerNode) => void;
  handleNavigationKeyDown: (e: KeyboardEvent) => void;
  t: TFunction;
}

export function useFolderGridShortcuts({
  activePane,
  activeGameId,
  currentPath,
  selectedCount,
  effectiveMutationsDisabled,
  focusedId,
  displayedFolders,
  clearGridSelection,
  handleBulkDeleteRequest,
  handleImportFiles,
  handleToggleFolder,
  handleNavigationKeyDown,
  t,
}: UseFolderGridShortcutsOptions) {
  const queryClient = useQueryClient();
  const { activeGame } = useActiveGame();
  return useCallback(
    (e: KeyboardEvent) => {
      if (e.defaultPrevented || isEditableKeyboardTarget(e.target)) return;
      if (activePane !== 'folderGrid') return;

      if (e.key === 'Escape' && selectedCount > 0) {
        e.preventDefault();
        clearGridSelection();
        return;
      }

      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'o') {
        e.preventDefault();
        if (effectiveMutationsDisabled) return;
        void openDialog({
          multiple: true,
          filters: [{ name: 'Mod Archives', extensions: ['zip', 'rar', '7z'] }],
        })
          .then((selected) => {
            if (!selected) return;
            const paths = Array.isArray(selected) ? selected : [selected];
            if (paths.length > 0) {
              void handleImportFiles(paths);
            }
          })
          .catch(() => undefined);
        return;
      }

      if (e.key === 'F5') {
        e.preventDefault();
        if (!activeGameId || isDemoMode) return;
        const scopePaths = currentPath.length > 0 ? [currentPath.join('/')] : null;
        void requestDiskReconcile({
          gameId: activeGameId,
          reason: 'ManualRepair',
          scopePaths,
          forceFull: scopePaths === null,
          queryClient,
          activeGame,
        })
          .then(({ isStillActiveGame }) => {
            if (isStillActiveGame) {
              toast.info(t('grid:toolbar.refresh_done', 'Folder refreshed from disk'));
            }
          })
          .catch((error) => {
            toast.error(
              t('grid:toolbar.refresh_failed', {
                error: formatAppError(error),
                defaultValue: `Failed to refresh folder: ${formatAppError(error)}`,
              }),
            );
          });
        return;
      }

      if (e.key === ' ' || e.code === 'Space') {
        const focusedFolder = focusedId
          ? displayedFolders.find((folder) => folder.path === focusedId)
          : undefined;
        if (focusedFolder && !effectiveMutationsDisabled) {
          e.preventDefault();
          handleToggleFolder(focusedFolder);
          return;
        }
      }

      if (e.key === 'Delete') {
        if (effectiveMutationsDisabled) {
          e.preventDefault();
          return;
        }
        if (selectedCount > 0) {
          e.preventDefault();
          handleBulkDeleteRequest();
          return;
        }
      }

      handleNavigationKeyDown(e);
    },
    [
      activeGame,
      activeGameId,
      activePane,
      clearGridSelection,
      currentPath,
      displayedFolders,
      effectiveMutationsDisabled,
      focusedId,
      handleBulkDeleteRequest,
      handleImportFiles,
      handleNavigationKeyDown,
      handleToggleFolder,
      queryClient,
      selectedCount,
      t,
    ],
  );
}
