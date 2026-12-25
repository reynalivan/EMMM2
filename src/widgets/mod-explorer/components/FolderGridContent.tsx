import { useState } from 'react';
import { CheckSquare, FolderOpen } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import FolderCard from './FolderCard';
import { FolderCard3d, FolderCard3dMediaLayer } from './FolderCard3d';
import FolderListRow from './FolderListRow';
import { cn } from '../../../shared/lib/utils';
import {
  ContextMenu,
  ContextMenuItem,
  ContextMenuSeparator,
} from '../../../shared/ui/components/ui/ContextMenu';
import { isFolderConflictProtected, normalizeWorkspacePath } from '@/features/workspace-runtime';
import type { WorkspaceExplorerNode } from '@/entities/workspace';
import type { useFolderGrid } from '../hooks/useFolderGrid';

type FolderGridModel = ReturnType<typeof useFolderGrid>;

interface FolderGridContentProps {
  model: FolderGridModel;
  visibleFolders: FolderGridModel['sortedFolders'];
  conflictPathSet: Set<string>;
  updatePathSet?: Set<string>;
  folderConflictScopes: string[];
  mutationsDisabled: boolean;
  switchDisabled: boolean;
  onSelectAll?: () => void;
  onToggleEnabled?: (folder: WorkspaceExplorerNode) => void;
  onInspectConflicts?: (folder: WorkspaceExplorerNode) => void;
  safeModeActive?: boolean;
  webGpuAvailable?: boolean;
  snapshotUrls?: Record<string, string>;
  renderLiveCard3d?: (folder: WorkspaceExplorerNode) => React.ReactNode;
  onOpenStudio?: (folder: WorkspaceExplorerNode) => void;
}

export default function FolderGridContent({
  model,
  visibleFolders,
  conflictPathSet,
  updatePathSet,
  folderConflictScopes,
  mutationsDisabled,
  switchDisabled,
  onSelectAll,
  onToggleEnabled,
  onInspectConflicts,
  safeModeActive = false,
  webGpuAvailable = false,
  snapshotUrls,
  renderLiveCard3d,
  onOpenStudio,
}: FolderGridContentProps) {
  const { t } = useTranslation(['grid']);
  const [liveCard3dPath, setLiveCard3dPath] = useState<string | null>(null);
  const {
    parentRef,
    virtualItems,
    totalSize,
    columnCount,
    cardWidth,
    isGridView,
    isCompactView,
    isCards3dView,
    hoveredImageTargetPath,
    handleDropCoverImageUrl,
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
            disabled={!onSelectAll || visibleFolders.length === 0}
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
            const sharedItemProps = (folder: WorkspaceExplorerNode) => {
              const protectedByConflict = isFolderConflictProtected(
                folder.path,
                folderConflictScopes,
              );
              const isSelected = isPathSelected(folder.path);
              return {
                protectedByConflict,
                itemProps: {
                  isSelected,
                  isActive: selectedModPath === folder.path,
                  onNavigate: handleNavigate,
                  onActivate: activateGridItem,
                  toggleSelection: toggleGridSelection,
                  onToggleEnabled: onToggleEnabled ?? handleToggleEnabledGuarded,
                  onToggleFavorite: handleToggleFavorite,
                  onEnableOnlyThis: handleEnableOnlyThis,
                  onRename: handleRenameRequest,
                  onDelete: handleDeleteRequest,
                  selectionSize: isSelected ? selectedCount : 0,
                  onBulkToggle: handleBulkToggle,
                  onBulkDelete: handleBulkDeleteRequest,
                  onBulkTag: handleBulkTagRequest,
                  onBulkFavorite: handleBulkFavorite,
                  onBulkSafe: handleBulkSafe,
                  onBulkPin: handleBulkPin,
                  onBulkMoveToObject: handleBulkMoveToObject,
                  onOpenMoveDialog: openMoveDialog,
                  onToggleSafe: handleToggleSafeRequest,
                  onSyncWithDb: handleSyncWithDb,
                  onInspectConflicts,
                  hasConflict: conflictPathSet.has(normalizeWorkspacePath(folder.path)),
                  hasUpdate: updatePathSet?.has(normalizeWorkspacePath(folder.path)) ?? false,
                  hasFolderNameConflict: protectedByConflict,
                  isLockedByParent: !!ancestorDisabledBy,
                  switchDisabled: switchDisabled || protectedByConflict,
                  pendingDesiredEnabled: getFolderPendingDesiredEnabled(folder),
                  isSwitchBusy: isFolderSwitchPending(folder),
                  mutationsDisabled: mutationsDisabled || protectedByConflict,
                },
              };
            };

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
                    const { itemProps } = sharedItemProps(folder);
                    const isLiveTarget = isCards3dView && liveCard3dPath === folder.path;
                    const cardElement = (
                      <FolderCard
                        folder={folder}
                        {...itemProps}
                        isRenaming={renamingId === folder.path}
                        onRenameSubmit={handleRenameSubmit}
                        onRenameCancel={handleRenameCancel}
                        isFocused={focusedId === folder.path}
                        compact={isCompactView}
                        isImageDropTarget={hoveredImageTargetPath === folder.path}
                        onDropImageUrl={handleDropCoverImageUrl}
                        mediaOverlay={
                          isCards3dView ? (
                            <FolderCard3dMediaLayer
                              snapshotUrl={snapshotUrls?.[folder.path]}
                              isLiveTarget={isLiveTarget}
                              safeModeActive={safeModeActive}
                              liveViewportSlot={
                                isLiveTarget && renderLiveCard3d
                                  ? renderLiveCard3d(folder)
                                  : undefined
                              }
                            />
                          ) : undefined
                        }
                      />
                    );
                    return (
                      <div key={folder.path} className="h-full min-w-0">
                        {isCards3dView ? (
                          <FolderCard3d
                            folder={folder}
                            isLiveTarget={isLiveTarget}
                            safeModeActive={safeModeActive}
                            webGpuAvailable={webGpuAvailable}
                            onRequestLive={setLiveCard3dPath}
                            onOpenStudio={(target) => onOpenStudio?.(target)}
                          >
                            {cardElement}
                          </FolderCard3d>
                        ) : (
                          cardElement
                        )}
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

            const { itemProps } = sharedItemProps(folder);
            return (
              <div
                key={folder.path}
                className="absolute top-0 left-0 w-full"
                style={{
                  height: `${virtualRow.size}px`,
                  transform: `translateY(${virtualRow.start}px)`,
                }}
              >
                <FolderListRow item={folder} {...itemProps} />
              </div>
            );
          })}
        </div>
      </div>
    </ContextMenu>
  );
}
