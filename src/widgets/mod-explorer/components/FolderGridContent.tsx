import { CheckSquare, FolderOpen } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import FolderCard from './FolderCard';
import FolderListRow from './FolderListRow';
import { cn } from '../../../shared/lib/utils';
import {
  ContextMenu,
  ContextMenuItem,
  ContextMenuSeparator,
} from '../../../shared/ui/components/ui/ContextMenu';
import { isFolderConflictProtected, normalizeWorkspacePath } from '@/features/workspace-runtime';
import type { useFolderGrid } from '../hooks/useFolderGrid';

type FolderGridModel = ReturnType<typeof useFolderGrid>;

interface FolderGridContentProps {
  model: FolderGridModel;
  visibleFolders: FolderGridModel['sortedFolders'];
  conflictPathSet: Set<string>;
  folderConflictScopes: string[];
  mutationsDisabled: boolean;
  switchDisabled: boolean;
  onSelectAll: () => void;
}

export default function FolderGridContent({
  model,
  visibleFolders,
  conflictPathSet,
  folderConflictScopes,
  mutationsDisabled,
  switchDisabled,
  onSelectAll,
}: FolderGridContentProps) {
  const { t } = useTranslation(['grid']);
  const {
    parentRef,
    virtualItems,
    totalSize,
    columnCount,
    cardWidth,
    isGridView,
    isPlaceholderData,
    isLoading,
    isError,
    selectedCount,
    isPathSelected,
    selectedModPath,
    handleNavigate,
    activateGridItem,
    toggleGridSelection,
    handleToggleEnabledGuarded,
    handleToggleFavorite,
    handleEnableOnlyThis,
    renamingId,
    handleRenameSubmit,
    handleRenameCancel,
    handleRenameRequest,
    handleDeleteRequest,
    focusedId,
    handleBulkToggle,
    handleBulkDeleteRequest,
    handleBulkTagRequest,
    handleBulkFavorite,
    handleBulkSafe,
    handleBulkPin,
    handleBulkMoveToObject,
    openMoveDialog,
    handleToggleSafeRequest,
    handleSyncWithDb,
    ancestorDisabledBy,
    isFolderSwitchPending,
    getFolderPendingDesiredEnabled,
    currentFolderPath,
    handleOpenCurrentFolderInExplorer,
  } = model;

  return (
    <ContextMenu
      content={
        <>
          <ContextMenuItem
            icon={CheckSquare}
            onClick={onSelectAll}
            disabled={visibleFolders.length === 0}
          >
            {t('context.select_all')}
          </ContextMenuItem>
          <ContextMenuSeparator />
          <ContextMenuItem
            icon={FolderOpen}
            onClick={() => {
              void handleOpenCurrentFolderInExplorer();
            }}
            disabled={currentFolderPath === null}
          >
            {t('context.open_explorer')}
          </ContextMenuItem>
        </>
      }
    >
      <div
        ref={parentRef}
        aria-busy={isPlaceholderData || undefined}
        className={cn(
          'folder-grid-scroll relative z-0 -mt-[var(--folder-grid-chrome-height)] min-h-0 min-w-0 flex-1 overflow-x-hidden overflow-y-auto px-4 pb-[var(--folder-grid-bottom-inset)] pt-[calc(var(--folder-grid-chrome-height)+var(--folder-grid-content-gap))] scrollbar-thin scrollbar-track-transparent scrollbar-thumb-base-content/20 transition-opacity duration-150 hover:scrollbar-thumb-base-content/40 motion-reduce:transition-none',
          isPlaceholderData ? 'opacity-70 pointer-events-none select-none' : 'opacity-100',
          !isLoading && !isError && visibleFolders.length > 0 ? 'block' : 'hidden',
        )}
      >
        <div
          key={currentFolderPath ?? 'workspace-root'}
          className="workspace-context-enter relative w-full"
          style={{ height: `${totalSize}px` }}
        >
          {virtualItems.map((virtualRow) => {
            if (isGridView) {
              const fromIndex = virtualRow.index * columnCount;
              const toIndex = Math.min(fromIndex + columnCount, visibleFolders.length);
              const rowItems = visibleFolders.slice(fromIndex, toIndex);

              return (
                <div
                  key={virtualRow.index}
                  className="absolute left-0 top-0 grid w-full justify-center gap-3 pb-3"
                  style={{
                    height: `${virtualRow.size}px`,
                    transform: `translateY(${virtualRow.start}px)`,
                    gridTemplateColumns: `repeat(${columnCount}, ${cardWidth}px)`,
                  }}
                >
                  {rowItems.map((folder) => {
                    const protectedByConflict = isFolderConflictProtected(
                      folder.path,
                      folderConflictScopes,
                    );
                    const folderMutationsDisabled = mutationsDisabled || protectedByConflict;
                    const isSelected = isPathSelected(folder.path);
                    return (
                      <div key={folder.path} className="h-full min-w-0">
                        <FolderCard
                          folder={folder}
                          isSelected={isSelected}
                          isActive={selectedModPath === folder.path}
                          onNavigate={handleNavigate}
                          onActivate={activateGridItem}
                          toggleSelection={toggleGridSelection}
                          onToggleEnabled={handleToggleEnabledGuarded}
                          onToggleFavorite={handleToggleFavorite}
                          onEnableOnlyThis={handleEnableOnlyThis}
                          isRenaming={renamingId === folder.path}
                          onRenameSubmit={handleRenameSubmit}
                          onRenameCancel={handleRenameCancel}
                          onRename={handleRenameRequest}
                          onDelete={handleDeleteRequest}
                          isFocused={focusedId === folder.path}
                          selectionSize={isSelected ? selectedCount : 0}
                          onBulkToggle={handleBulkToggle}
                          onBulkDelete={handleBulkDeleteRequest}
                          onBulkTag={handleBulkTagRequest}
                          onBulkFavorite={handleBulkFavorite}
                          onBulkSafe={handleBulkSafe}
                          onBulkPin={handleBulkPin}
                          onBulkMoveToObject={handleBulkMoveToObject}
                          onOpenMoveDialog={openMoveDialog}
                          onToggleSafe={handleToggleSafeRequest}
                          onSyncWithDb={handleSyncWithDb}
                          hasConflict={conflictPathSet.has(normalizeWorkspacePath(folder.path))}
                          hasFolderNameConflict={protectedByConflict}
                          isLockedByParent={!!ancestorDisabledBy}
                          switchDisabled={switchDisabled || protectedByConflict}
                          pendingDesiredEnabled={getFolderPendingDesiredEnabled(folder)}
                          isSwitchBusy={isFolderSwitchPending(folder)}
                          mutationsDisabled={folderMutationsDisabled}
                        />
                      </div>
                    );
                  })}
                </div>
              );
            }

            const folder = visibleFolders[virtualRow.index];
            if (!folder) {
              return null;
            }

            const protectedByConflict = isFolderConflictProtected(
              folder.path,
              folderConflictScopes,
            );
            const folderMutationsDisabled = mutationsDisabled || protectedByConflict;
            const isSelected = isPathSelected(folder.path);
            return (
              <div
                key={folder.path}
                className="absolute top-0 left-0 w-full"
                style={{
                  height: `${virtualRow.size}px`,
                  transform: `translateY(${virtualRow.start}px)`,
                }}
              >
                <FolderListRow
                  item={folder}
                  isSelected={isSelected}
                  isActive={selectedModPath === folder.path}
                  onActivate={activateGridItem}
                  toggleSelection={toggleGridSelection}
                  onToggleEnabled={handleToggleEnabledGuarded}
                  selectionSize={isSelected ? selectedCount : 0}
                  onBulkToggle={handleBulkToggle}
                  onBulkDelete={handleBulkDeleteRequest}
                  onBulkTag={handleBulkTagRequest}
                  onBulkFavorite={handleBulkFavorite}
                  onBulkSafe={handleBulkSafe}
                  onBulkPin={handleBulkPin}
                  onBulkMoveToObject={handleBulkMoveToObject}
                  onRename={handleRenameRequest}
                  onDelete={handleDeleteRequest}
                  onToggleFavorite={handleToggleFavorite}
                  onEnableOnlyThis={handleEnableOnlyThis}
                  onOpenMoveDialog={openMoveDialog}
                  onToggleSafe={handleToggleSafeRequest}
                  onSyncWithDb={handleSyncWithDb}
                  hasConflict={conflictPathSet.has(normalizeWorkspacePath(folder.path))}
                  hasFolderNameConflict={protectedByConflict}
                  switchDisabled={switchDisabled || protectedByConflict}
                  pendingDesiredEnabled={getFolderPendingDesiredEnabled(folder)}
                  isSwitchBusy={isFolderSwitchPending(folder)}
                  mutationsDisabled={folderMutationsDisabled}
                />
              </div>
            );
          })}
        </div>
      </div>
    </ContextMenu>
  );
}
