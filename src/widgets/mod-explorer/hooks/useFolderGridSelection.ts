import { useCallback, useEffect, useMemo, useRef } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import type { ModFolder } from '@/entities/game-object';
import type { WorkspaceExplorerNode, WorkspaceExplorerSelectionModel } from '@/entities/workspace';
import {
  isWorkspaceExplorerPathSelected,
  workspaceExplorerSelectionCount,
} from '@/entities/workspace';
import { workspaceKeys } from '@/features/workspace-runtime';
import type { WorkspaceExplorerSelectionEffect } from '@/features/workspace-runtime';
import { publishQueryInvalidations } from '@/shared/lib/queryRefresh';
import { useFolderNavigation } from './useFolderNavigation';
import { useRangeSelection } from '../../../shared/lib/hooks/useRangeSelection';
import { normalizeWorkspacePath } from '@/features/workspace-runtime';
import { openFolderConflictManagerDialog } from '@/features/workspace-runtime';

const getFolderPath = (folder: ModFolder) => folder.path;

function isNavigableExplorerItem(
  item: ModFolder & Partial<Pick<WorkspaceExplorerNode, 'can_navigate' | 'display_mode'>>,
): boolean {
  if (!item.is_directory) {
    return false;
  }
  if (item.display_mode === 'internal_assets' || item.node_type === 'InternalAssets') {
    return false;
  }
  return (
    item.can_navigate ??
    (item.node_type === 'ContainerFolder' || item.node_type === 'VariantContainer')
  );
}

interface UseFolderGridSelectionOptions {
  sortedFolders: ModFolder[];
  selectedModPath?: string | null;
  selection: WorkspaceExplorerSelectionModel;
  createAllMatchingCommit: (
    selection: Extract<WorkspaceExplorerSelectionModel, { mode: 'all_matching' }> | null,
    validateListingRevision?: boolean,
  ) => Pick<WorkspaceExplorerSelectionEffect, 'isCurrent' | 'onApplied'>;
  selectAllMatching: () => void;
  currentPath: string[];
  isGridView: boolean;
  columnCount: number;
  isMobile: boolean;
  scrollToIndex: (index: number, options: { align: 'auto' | 'start' | 'center' | 'end' }) => void;
  selectMod: (
    path: string | null,
    mobilePane?: 'sidebar' | 'grid' | 'details',
    selectionEffect?: WorkspaceExplorerSelectionEffect,
  ) => boolean;
  handleNavigate: (folderName: string) => void;
  handleBreadcrumbClick: (index: number) => void;
  handleDeleteRequest: (folder: ModFolder) => void;
  handleRenameRequest: (folder: ModFolder) => void;
}

export function useFolderGridSelection({
  sortedFolders,
  selectedModPath = null,
  selection,
  createAllMatchingCommit,
  selectAllMatching,
  currentPath,
  isGridView,
  columnCount,
  isMobile,
  scrollToIndex,
  selectMod,
  handleNavigate,
  handleBreadcrumbClick,
  handleDeleteRequest,
  handleRenameRequest,
}: UseFolderGridSelectionOptions) {
  const queryClient = useQueryClient();
  const { anchorId, setAnchorId, getRange } = useRangeSelection(sortedFolders, getFolderPath);
  const conflictGroupsByPath = useMemo(
    () =>
      new Map(
        sortedFolders.flatMap((folder) =>
          folder.conflict_group_id ? [[folder.path, folder.conflict_group_id] as const] : [],
        ),
      ),
    [sortedFolders],
  );
  const visiblePathKeys = useMemo(
    () => new Set(sortedFolders.map((folder) => normalizeWorkspacePath(folder.path))),
    [sortedFolders],
  );
  const createSelectionEffect = useCallback(
    (nextSelection: WorkspaceExplorerSelectionModel): WorkspaceExplorerSelectionEffect => {
      if (nextSelection.mode === 'all_matching') {
        return {
          gridSelection: [],
          affectedPaths: [...nextSelection.excludedPaths],
          ...createAllMatchingCommit(nextSelection),
        };
      }

      const currentSnapshotCommit = createAllMatchingCommit(null, false);
      return {
        gridSelection: [...nextSelection.paths],
        isCurrent: currentSnapshotCommit.isCurrent,
        ...(selection.mode === 'all_matching'
          ? { onApplied: currentSnapshotCommit.onApplied }
          : {}),
      };
    },
    [createAllMatchingCommit, selection.mode],
  );

  useEffect(() => {
    if (!anchorId || visiblePathKeys.has(normalizeWorkspacePath(anchorId))) {
      return;
    }

    const nextSelectedPath = sortedFolders.find((folder) =>
      isWorkspaceExplorerPathSelected(selection, folder.path),
    )?.path;
    if (nextSelectedPath) {
      setAnchorId(nextSelectedPath);
    }
  }, [anchorId, selection, setAnchorId, sortedFolders, visiblePathKeys]);

  const selectionRef = useRef(selection);
  const sortedFoldersRef = useRef(sortedFolders);
  const selectedModPathRef = useRef(selectedModPath);
  const getRangeRef = useRef(getRange);
  useEffect(() => {
    selectionRef.current = selection;
    sortedFoldersRef.current = sortedFolders;
    selectedModPathRef.current = selectedModPath;
    getRangeRef.current = getRange;
  }, [selection, sortedFolders, selectedModPath, getRange]);

  const handleActivateItem = useCallback(
    (path: string) => {
      const conflictGroupId = conflictGroupsByPath.get(path);
      if (conflictGroupId) {
        openFolderConflictManagerDialog(conflictGroupId);
        return;
      }
      const selectionEffect = createSelectionEffect(selectionRef.current);
      if (!selectMod(path, isMobile ? 'details' : undefined, selectionEffect)) {
        return;
      }

      const activeSelectedModPath = selectedModPathRef.current;
      if (
        activeSelectedModPath &&
        normalizeWorkspacePath(activeSelectedModPath) === normalizeWorkspacePath(path)
      ) {
        void publishQueryInvalidations(queryClient, [workspaceKeys.previews], 'active');
      }
      setAnchorId(path);
    },
    [conflictGroupsByPath, createSelectionEffect, isMobile, queryClient, selectMod, setAnchorId],
  );

  const handleToggleSelection = useCallback(
    (path: string, multi: boolean, isShift?: boolean) => {
      const conflictGroupId = conflictGroupsByPath.get(path);
      if (conflictGroupId) {
        openFolderConflictManagerDialog(conflictGroupId);
        return;
      }
      const currentSelection = selectionRef.current;
      if (isShift) {
        const range = getRangeRef
          .current(path)
          ?.filter((rangePath) => !conflictGroupsByPath.has(rangePath));
        if (range) {
          let nextSelection: WorkspaceExplorerSelectionModel;
          if (currentSelection.mode === 'all_matching') {
            const excludedPaths = new Set(currentSelection.excludedPaths);
            for (const rangePath of range) {
              excludedPaths.delete(rangePath);
            }
            nextSelection = { ...currentSelection, excludedPaths };
          } else {
            nextSelection = {
              mode: 'explicit',
              paths: new Set([...currentSelection.paths, ...range]),
            };
          }
          if (
            !selectMod(path, isMobile ? 'details' : undefined, createSelectionEffect(nextSelection))
          ) {
            return;
          }
          return;
        }
      }

      let nextSelectedModPath: string | null = path;
      let nextSelectionSize = 1;
      let nextSelection: WorkspaceExplorerSelectionModel;
      if (currentSelection.mode === 'explicit') {
        const nextPaths = new Set(multi ? currentSelection.paths : []);
        if (nextPaths.has(path)) {
          nextPaths.delete(path);
        } else {
          nextPaths.add(path);
        }
        nextSelectionSize = nextPaths.size;
        const nextPathEntries = Array.from(nextPaths);
        nextSelectedModPath = nextPathEntries[nextPathEntries.length - 1] ?? null;
        nextSelection = { mode: 'explicit', paths: nextPaths };
      } else if (multi) {
        const wasSelected = isWorkspaceExplorerPathSelected(currentSelection, path);
        nextSelectionSize =
          workspaceExplorerSelectionCount(currentSelection) + (wasSelected ? -1 : 1);
        const excludedPaths = new Set(currentSelection.excludedPaths);
        if (wasSelected) {
          excludedPaths.add(path);
        } else {
          excludedPaths.delete(path);
        }
        nextSelection = { ...currentSelection, excludedPaths };
        if (wasSelected) {
          nextSelectedModPath =
            sortedFoldersRef.current.find(
              (folder) =>
                folder.path !== path &&
                isWorkspaceExplorerPathSelected(currentSelection, folder.path),
            )?.path ?? null;
        }
      } else {
        nextSelection = { mode: 'explicit', paths: new Set([path]) };
      }

      if (
        !selectMod(
          nextSelectedModPath,
          isMobile && nextSelectionSize === 1 ? 'details' : undefined,
          createSelectionEffect(nextSelection),
        )
      ) {
        return;
      }
      setAnchorId(path);
    },
    [conflictGroupsByPath, createSelectionEffect, isMobile, selectMod, setAnchorId],
  );

  const { focusedId, handleKeyDown } = useFolderNavigation({
    items: sortedFolders,
    gridColumns: isGridView ? columnCount : 1,
    getId: (item: ModFolder) => item.path,
    onNavigate: (item: ModFolder) => {
      if (item.conflict_group_id) {
        openFolderConflictManagerDialog(item.conflict_group_id);
        return;
      }
      if (isNavigableExplorerItem(item)) {
        handleNavigate(item.folder_name);
      }
    },
    onSelectionChange: (item: ModFolder, multi: boolean, isShift?: boolean) =>
      handleToggleSelection(item.path, multi, isShift),
    onSelectAll: selectAllMatching,
    onDelete: (items: ModFolder[]) => {
      if (items.length > 0) {
        if (items[0].conflict_group_id) {
          openFolderConflictManagerDialog(items[0].conflict_group_id);
        } else {
          handleDeleteRequest(items[0]);
        }
      }
    },
    onRename: (item: ModFolder) => {
      if (item.conflict_group_id) {
        openFolderConflictManagerDialog(item.conflict_group_id);
      } else {
        handleRenameRequest(item);
      }
    },
    onGoUp: () => {
      if (currentPath.length > 0) {
        handleBreadcrumbClick(currentPath.length - 2);
      }
    },
    onFocusChange: (nextId: string | null) => {
      const nextIndex = sortedFolders.findIndex((folder) => folder.path === nextId);
      if (nextIndex === -1) {
        return;
      }

      const rowIndex = isGridView ? Math.floor(nextIndex / columnCount) : nextIndex;
      scrollToIndex(rowIndex, { align: 'auto' });
    },
  });

  return {
    focusedId,
    handleKeyDown,
    handleToggleSelection,
    handleActivateItem,
  };
}
