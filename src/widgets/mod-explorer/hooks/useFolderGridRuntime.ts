import { useEffect, useMemo, useRef, useState } from 'react';
import { useResponsive } from '../../../shared/lib/hooks/useResponsive';
import { useWorkspaceExplorerPages, useWorkspaceViewModel } from '@/features/workspace-runtime';
import { useFolderGridLayout } from './useFolderGridLayout';
import type { ViewMode } from '@/entities/mod';
import type { WorkspaceExplorerQuery } from '@/entities/workspace';
import { useAppStore } from '@/app/store';
import { canonicalPathKey } from '@/shared/lib/pathKey';
import type { FolderNameConflictGroup } from '@/shared/api/tauri/bindings';
import type { WorkspaceExplorerNode } from '@/entities/workspace';
import { maskWorkspaceNodeCapabilities } from '@/features/workspace-runtime';

const EMPTY_FOLDER_CONFLICTS: FolderNameConflictGroup[] = [];

export function groupExplorerConflictNodes(
  folders: WorkspaceExplorerNode[],
  conflicts: FolderNameConflictGroup[],
): WorkspaceExplorerNode[] {
  if (conflicts.length === 0) return folders;
  const groupsByPath = new Map(
    conflicts.flatMap((group) =>
      group.candidates.map((candidate) => [canonicalPathKey(candidate.path), group] as const),
    ),
  );
  const seenGroups = new Set<string>();
  return folders.flatMap((folder) => {
    const pathKey = canonicalPathKey(folder.path);
    const group = groupsByPath.get(pathKey);
    if (!group || !pathKey) return [folder];
    const parentKey = pathKey.slice(0, Math.max(0, pathKey.lastIndexOf('/')));
    const siblingGroupKey = `${group.group_id}\0${parentKey}`;
    if (seenGroups.has(siblingGroupKey)) return [];
    seenGroups.add(siblingGroupKey);
    return [
      {
        ...maskWorkspaceNodeCapabilities(folder, true),
        name: group.display_name,
        display_name: group.display_name,
        conflict_group_id: group.group_id,
        can_navigate: false,
      },
    ];
  });
}

interface UseFolderGridRuntimeOptions {
  activeGameId: string | undefined;
  viewMode: ViewMode;
  currentPath: string[];
  explorerSubPath: string | undefined;
  explorerScrollOffset: number;
  setExplorerScrollOffset: (offset: number) => void;
  sortField: 'name' | 'modified_at' | 'size_bytes';
  sortOrder: 'asc' | 'desc';
  explorerSearchQuery: string;
  displayFilter?: (
    folders: WorkspaceExplorerNode[],
    ancestorDisabledBy: string | null,
  ) => WorkspaceExplorerNode[];
}

export const EXPLORER_SEARCH_DEBOUNCE_MS = 200;

export function useDebouncedExplorerSearchQuery(searchQuery: string): string {
  const [debouncedSearchQuery, setDebouncedSearchQuery] = useState(searchQuery);

  useEffect(() => {
    const timeoutId = window.setTimeout(
      () => setDebouncedSearchQuery(searchQuery),
      EXPLORER_SEARCH_DEBOUNCE_MS,
    );
    return () => window.clearTimeout(timeoutId);
  }, [searchQuery]);

  return debouncedSearchQuery;
}

export function getPreviousExplorerSubPath(
  explorerSubPath: string | undefined,
): string | undefined {
  if (!explorerSubPath) {
    return undefined;
  }

  const normalized = explorerSubPath.replace(/\\/g, '/').replace(/\/+$/, '');
  const separatorIndex = normalized.lastIndexOf('/');
  return separatorIndex > 0 ? normalized.slice(0, separatorIndex) : undefined;
}

export function useFolderGridRuntime({
  activeGameId,
  viewMode,
  currentPath,
  explorerSubPath,
  explorerScrollOffset,
  setExplorerScrollOffset,
  sortField,
  sortOrder,
  explorerSearchQuery,
  displayFilter,
}: UseFolderGridRuntimeOptions) {
  const { isMobile } = useResponsive();
  const safetyFilter = useAppStore((state) => state.safetyFilter);
  const debouncedExplorerSearchQuery = useDebouncedExplorerSearchQuery(explorerSearchQuery);
  const isExplorerSearchPending = explorerSearchQuery !== debouncedExplorerSearchQuery;
  const parentRef = useRef<HTMLDivElement>(null);
  const {
    data: workspace,
    isLoading: isWorkspaceLoading,
    isFetching: isWorkspaceFetching,
    isError: isWorkspaceError,
    error: workspaceError,
    isPlaceholderData,
  } = useWorkspaceViewModel();
  const explorerQuery = useMemo<WorkspaceExplorerQuery | null>(
    () =>
      activeGameId
        ? {
            game_id: activeGameId,
            explorer_sub_path: explorerSubPath ?? null,
            search_query: debouncedExplorerSearchQuery.trim() || null,
            sort_field: sortField,
            sort_order: sortOrder,
            safety_filter: safetyFilter,
          }
        : null,
    [
      activeGameId,
      debouncedExplorerSearchQuery,
      explorerSubPath,
      safetyFilter,
      sortField,
      sortOrder,
    ],
  );
  const sourceAvailable = workspace?.runtime?.source_state.status !== 'unavailable';
  const explorerPages = useWorkspaceExplorerPages(explorerQuery, {
    enabled: Boolean(
      workspace &&
      (!workspace.runtime?.game_id || workspace.runtime.game_id === activeGameId) &&
      !isPlaceholderData &&
      sourceAvailable,
    ),
  });
  const previousExplorerSubPath = getPreviousExplorerSubPath(explorerSubPath);
  const [isPreviousFolderMenuOpen, setIsPreviousFolderMenuOpen] = useState(false);
  const [previousFolderSearch, setPreviousFolderSearch] = useState('');
  const debouncedPreviousFolderSearch = useDebouncedExplorerSearchQuery(previousFolderSearch);
  const effectivePreviousFolderSearch = previousFolderSearch.trim()
    ? debouncedPreviousFolderSearch.trim()
    : '';

  useEffect(() => {
    setIsPreviousFolderMenuOpen(false);
    setPreviousFolderSearch('');
  }, [explorerSubPath]);

  const previousExplorerQuery = useMemo<WorkspaceExplorerQuery | null>(
    () =>
      activeGameId
        ? {
            game_id: activeGameId,
            explorer_sub_path: previousExplorerSubPath ?? null,
            search_query: effectivePreviousFolderSearch || null,
            sort_field: 'name',
            sort_order: 'asc',
            safety_filter: 'all',
          }
        : null,
    [activeGameId, effectivePreviousFolderSearch, previousExplorerSubPath],
  );
  const previousExplorerPages = useWorkspaceExplorerPages(previousExplorerQuery, {
    enabled: Boolean(
      workspace && sourceAvailable && currentPath.length > 1 && isPreviousFolderMenuOpen,
    ),
  });

  const rawResponse = workspace?.explorer;
  const rawFolders = explorerPages.items;
  const previousFolders = previousExplorerPages.items;
  const folderConflicts = useAppStore((state) =>
    activeGameId
      ? (state.folderConflictsByGame[activeGameId] ?? EMPTY_FOLDER_CONFLICTS)
      : EMPTY_FOLDER_CONFLICTS,
  );
  const sortedFolders = useMemo(
    () => groupExplorerConflictNodes(rawFolders, folderConflicts),
    [rawFolders, folderConflicts],
  );
  const ancestorDisabledBy = rawResponse?.ancestor_disabled_by ?? null;
  const displayedFolders = useMemo(
    () => (displayFilter ? displayFilter(sortedFolders, ancestorDisabledBy) : sortedFolders),
    [ancestorDisabledBy, displayFilter, sortedFolders],
  );
  const {
    fetchNextPage: fetchNextExplorerPage,
    hasNextPage: hasNextExplorerPage,
    isFetchingNextPage: isFetchingNextExplorerPage,
  } = explorerPages;
  const isCompactView = false;
  const isCards3dView = viewMode === 'cards3d' && !isMobile;
  const isGridView =
    (viewMode === 'grid' || viewMode === 'compact' || viewMode === 'cards3d') && !isMobile;
  const layout = useFolderGridLayout({
    parentRef,
    explorerSubPath,
    explorerScrollOffset,
    setExplorerScrollOffset,
    isGridView,
    isCompactView,
    isCards3dView,
    itemCount: displayedFolders.length,
  });
  const lastVirtualIndex = layout.virtualItems[layout.virtualItems.length - 1]?.index;

  useEffect(() => {
    if (
      lastVirtualIndex === undefined ||
      !hasNextExplorerPage ||
      isFetchingNextExplorerPage ||
      displayedFolders.length === 0
    ) {
      return;
    }

    const lastVisibleItemIndex = isGridView
      ? (lastVirtualIndex + 1) * layout.columnCount - 1
      : lastVirtualIndex;
    const preloadThreshold = Math.max(10, layout.columnCount * 2);
    if (lastVisibleItemIndex >= displayedFolders.length - preloadThreshold) {
      void fetchNextExplorerPage();
    }
  }, [
    displayedFolders.length,
    fetchNextExplorerPage,
    hasNextExplorerPage,
    isFetchingNextExplorerPage,
    isGridView,
    lastVirtualIndex,
    layout.columnCount,
  ]);

  const explorerLoading = sourceAvailable && explorerPages.isLoading;

  return {
    parentRef,
    isMobile,
    isGridView,
    isCompactView,
    isCards3dView,
    workspace,
    rawResponse,
    rawFolders,
    previousFolders,
    hasMorePreviousFolders: previousExplorerPages.hasNextPage,
    isLoadingMorePreviousFolders: previousExplorerPages.isFetchingNextPage,
    loadMorePreviousFolders: previousExplorerPages.fetchNextPage,
    setIsPreviousFolderMenuOpen,
    setPreviousFolderSearch,
    sortedFolders,
    displayedFolders,
    explorerQuery,
    isExplorerSearchPending,
    totalMatching: explorerPages.totalMatching,
    displayedMatching: explorerPages.totalMatching - (rawFolders.length - sortedFolders.length),
    listingRevision: explorerPages.listingRevision,
    isLoading: isWorkspaceLoading || explorerLoading,
    isRefreshing: (isWorkspaceFetching && !isWorkspaceLoading) || explorerPages.isFetchingNextPage,
    isError: isWorkspaceError || explorerPages.isError,
    error: workspaceError ?? explorerPages.error,
    isPlaceholderData,
    ...layout,
  };
}
