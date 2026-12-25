import {
  Box,
  Camera,
  CloudDownload,
  Copy,
  FolderX,
  Search,
  ChevronLeft,
  ArrowUpCircle,
  ArrowUpDown,
  FolderPlus,
  LayoutGrid,
  List,
  LoaderCircle,
  MoreHorizontal,
  Power,
  CircleDot,
} from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { SortField, SortOrder, ViewMode } from '@/entities/mod';
import type { WorkspaceExplorerNode } from '@/entities/workspace';
import { LiquidSurface } from '@/shared/ui/liquid';
import ExplorerBreadcrumbs from './Breadcrumbs';
import ReconcileWarningsButton from './ReconcileWarningsButton';

const SORT_OPTIONS = [
  { value: 'name:asc', field: 'name', order: 'asc', labelKey: 'toolbar.sort_name_asc' },
  { value: 'name:desc', field: 'name', order: 'desc', labelKey: 'toolbar.sort_name_desc' },
  {
    value: 'modified_at:asc',
    field: 'modified_at',
    order: 'asc',
    labelKey: 'toolbar.sort_date_asc',
  },
  {
    value: 'modified_at:desc',
    field: 'modified_at',
    order: 'desc',
    labelKey: 'toolbar.sort_date_desc',
  },
  { value: 'size_bytes:asc', field: 'size_bytes', order: 'asc', labelKey: 'toolbar.sort_size_asc' },
  {
    value: 'size_bytes:desc',
    field: 'size_bytes',
    order: 'desc',
    labelKey: 'toolbar.sort_size_desc',
  },
] as const;

export interface FolderGridToolbarProps {
  isMobile: boolean;
  currentPath: string[];
  handleBreadcrumbClick: (index: number) => void;
  previousFolderItems: WorkspaceExplorerNode[];
  hasMorePreviousFolders?: boolean;
  isLoadingMorePreviousFolders?: boolean;
  loadMorePreviousFolders?: () => Promise<unknown> | void;
  handleNavigate: (folderName: string) => void;
  handleNavigateToSibling?: (folderName: string) => void;
  onPreviousFolderOpenChange?: (open: boolean) => void;
  onPreviousFolderSearchChange?: (query: string) => void;
  handleGoHome: () => void;
  setMobilePane: (pane: 'sidebar' | 'grid' | 'details') => void;
  sortField: SortField;
  sortOrder: SortOrder;
  setSortField: (field: SortField) => void;
  setSortOrder: (order: SortOrder) => void;
  viewMode: ViewMode;
  setViewMode: (mode: ViewMode) => void;
  explorerSearchQuery: string;
  setExplorerSearch: (query: string) => void;
  canCreateFolder: boolean;
  onCreateFolder: () => void;
  isRefreshing?: boolean;
  filterEnabledOnly?: boolean;
  onToggleFilterEnabled?: () => void;
  singleSelect?: boolean;
  onToggleSingleSelect?: () => void;
  updateCount?: number;
  filterUpdatesOnly?: boolean;
  onToggleFilterUpdates?: () => void;
  onCheckUpdates?: () => void;
  isCheckingUpdates?: boolean;
  onGenerateCovers?: () => void;
  onCleanUpModFiles?: () => void;
  onCleanEmptyFolders?: () => void;
  isActionBusy?: boolean;
  isOffline?: boolean;
}

export default function FolderGridToolbar({
  isMobile,
  currentPath,
  handleBreadcrumbClick,
  previousFolderItems,
  hasMorePreviousFolders,
  isLoadingMorePreviousFolders,
  loadMorePreviousFolders,
  handleNavigate,
  handleNavigateToSibling,
  onPreviousFolderOpenChange,
  onPreviousFolderSearchChange,
  handleGoHome,
  setMobilePane,
  sortField,
  sortOrder,
  setSortField,
  setSortOrder,
  viewMode,
  setViewMode,
  explorerSearchQuery,
  setExplorerSearch,
  canCreateFolder,
  onCreateFolder,
  isRefreshing = false,
  filterEnabledOnly = false,
  onToggleFilterEnabled,
  singleSelect = false,
  onToggleSingleSelect,
  updateCount = 0,
  filterUpdatesOnly = false,
  onToggleFilterUpdates,
  onCheckUpdates,
  isCheckingUpdates = false,
  onGenerateCovers,
  onCleanUpModFiles,
  onCleanEmptyFolders,
  isActionBusy = false,
  isOffline = false,
}: FolderGridToolbarProps) {
  const { t } = useTranslation(['grid']);
  const [isSearchActive, setIsSearchActive] = useState(false);
  const [isSortOpen, setIsSortOpen] = useState(false);
  const [isViewOpen, setIsViewOpen] = useState(false);
  const [isMoreOpen, setIsMoreOpen] = useState(false);
  const sortMenuRef = useRef<HTMLDivElement>(null);
  const viewMenuRef = useRef<HTMLDivElement>(null);
  const moreMenuRef = useRef<HTMLDivElement>(null);
  const selectedSortOption =
    SORT_OPTIONS.find((option) => option.field === sortField && option.order === sortOrder) ??
    SORT_OPTIONS[0];
  const selectedSort = selectedSortOption.value;

  const handleSortChange = (value: string) => {
    const option = SORT_OPTIONS.find((candidate) => candidate.value === value);
    if (!option) return;

    setSortField(option.field);
    setSortOrder(option.order);
  };

  useEffect(() => {
    if (!isSortOpen && !isViewOpen && !isMoreOpen) return;

    const closeWhenOutside = (event: MouseEvent) => {
      if (!sortMenuRef.current?.contains(event.target as Node)) {
        setIsSortOpen(false);
      }
      if (!viewMenuRef.current?.contains(event.target as Node)) {
        setIsViewOpen(false);
      }
      if (!moreMenuRef.current?.contains(event.target as Node)) {
        setIsMoreOpen(false);
      }
    };
    const closeOnEscape = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        setIsSortOpen(false);
        setIsViewOpen(false);
        setIsMoreOpen(false);
      }
    };

    document.addEventListener('mousedown', closeWhenOutside);
    document.addEventListener('keydown', closeOnEscape);
    return () => {
      document.removeEventListener('mousedown', closeWhenOutside);
      document.removeEventListener('keydown', closeOnEscape);
    };
  }, [isSortOpen, isViewOpen, isMoreOpen]);

  return (
    <div
      className="folder-grid-action-bar relative z-30 mt-[var(--workspace-topbar-height)] block w-full shrink-0 border-b border-base-content/8 bg-base-100"
      data-testid="folder-grid-toolbar"
    >
      <div
        className="folder-grid-toolbar flex min-h-14 flex-col gap-1 px-4 py-2 md:flex-row md:items-center md:justify-between md:gap-3"
        data-testid="folder-grid-toolbar-layout"
      >
        <div
          className="folder-grid-toolbar-breadcrumbs flex h-8 min-w-0 items-center gap-2"
          data-testid="folder-grid-toolbar-breadcrumbs"
        >
          <button
            onClick={() => setMobilePane('sidebar')}
            className="btn btn-ghost btn-sm btn-square text-base-content/50 hover:text-base-content md:hidden"
          >
            <ChevronLeft size={20} />
          </button>

          <ExplorerBreadcrumbs
            path={currentPath}
            onNavigate={handleBreadcrumbClick}
            previousFolderItems={previousFolderItems}
            hasMorePreviousFolders={hasMorePreviousFolders}
            isLoadingMorePreviousFolders={isLoadingMorePreviousFolders}
            loadMorePreviousFolders={loadMorePreviousFolders}
            onNavigateToPreviousFolder={handleNavigateToSibling ?? handleNavigate}
            onPreviousFolderOpenChange={onPreviousFolderOpenChange}
            onPreviousFolderSearchChange={onPreviousFolderSearchChange}
            onGoHome={handleGoHome}
            isRootHidden
          />
          {isRefreshing && (
            <span className="flex shrink-0" role="status" aria-label={t('status.loading')}>
              <LoaderCircle
                size={14}
                className="animate-spin text-base-content/45 motion-reduce:animate-none"
                aria-hidden="true"
              />
            </span>
          )}
        </div>

        <div
          className="folder-grid-toolbar-controls flex w-full min-w-0 items-center justify-end gap-2 md:w-auto md:shrink-0"
          data-testid="folder-grid-toolbar-controls"
        >
          <label
            data-testid="mod-grid-search"
            className={`folder-grid-search group relative h-8 max-w-full shrink-0 transition-[width] duration-150 ease-out ${
              isSearchActive || explorerSearchQuery ? 'is-expanded w-56' : 'w-8'
            }`}
          >
            <span
              data-testid="mod-grid-search-icon"
              className="pointer-events-none absolute left-2.5 top-1/2 z-10 -translate-y-1/2 text-base-content/45 transition-colors group-focus-within:text-primary"
            >
              <Search size={16} aria-hidden="true" />
            </span>
            <input
              type="search"
              placeholder={t('toolbar.search_placeholder')}
              aria-label={t('toolbar.search_placeholder')}
              className={`input input-sm h-8 w-full border-base-content/8 bg-base-300/50 pl-9 pr-2 text-base-content placeholder:text-base-content/30 focus:bg-base-100 ${
                isSearchActive || explorerSearchQuery
                  ? 'opacity-100'
                  : 'cursor-pointer border-transparent bg-transparent opacity-0'
              }`}
              value={explorerSearchQuery}
              onChange={(event) => setExplorerSearch(event.target.value)}
              onFocus={() => setIsSearchActive(true)}
              onBlur={() => setIsSearchActive(false)}
            />
          </label>

          {(onToggleFilterEnabled || onToggleSingleSelect) && (
            <div className="flex shrink-0 items-center gap-0.5 rounded-lg border border-base-content/10 bg-base-200/45 p-0.5">
              {onToggleFilterEnabled && (
                <button
                  type="button"
                  data-testid="filter-enabled-pill"
                  aria-pressed={filterEnabledOnly}
                  onClick={onToggleFilterEnabled}
                  className={`btn btn-xs h-7 gap-1 shrink-0 ${
                    filterEnabledOnly
                      ? 'btn-primary'
                      : 'btn-ghost text-base-content/75 hover:bg-base-content/8 hover:text-base-content'
                  }`}
                  title={t('toolbar.filter_enabled_title')}
                  aria-label={t('toolbar.filter_enabled')}
                >
                  <Power size={13} aria-hidden="true" />
                  <span className="hidden xl:inline">{t('toolbar.filter_enabled')}</span>
                </button>
              )}

              {onToggleSingleSelect && (
                <button
                  type="button"
                  data-testid="single-select-pill"
                  aria-pressed={singleSelect}
                  onClick={onToggleSingleSelect}
                  className={`btn btn-xs h-7 gap-1 shrink-0 ${
                    singleSelect
                      ? 'btn-primary'
                      : 'btn-ghost text-base-content/75 hover:bg-base-content/8 hover:text-base-content'
                  }`}
                  title={`${t('toolbar.single_select_title')} (Space)`}
                  aria-label={t('toolbar.single_select')}
                >
                  <CircleDot size={13} aria-hidden="true" />
                  <span className="hidden xl:inline">{t('toolbar.single_select')}</span>
                </button>
              )}
            </div>
          )}

          {onToggleFilterUpdates && (updateCount > 0 || filterUpdatesOnly) && (
            <button
              type="button"
              data-testid="filter-updates-pill"
              aria-pressed={filterUpdatesOnly}
              onClick={onToggleFilterUpdates}
              className={`btn btn-xs h-8 gap-1 shrink-0 ${
                filterUpdatesOnly
                  ? 'btn-primary'
                  : 'btn-ghost border border-primary/25 text-primary hover:bg-primary/10'
              }`}
              title={t('toolbar.filter_updates_title')}
            >
              <ArrowUpCircle size={13} aria-hidden="true" />
              <span className="tabular-nums">
                {t('toolbar.updates_pill', { count: updateCount })}
              </span>
            </button>
          )}

          {(onCheckUpdates || canCreateFolder) && (
            <div className="flex shrink-0 items-center gap-0.5 rounded-lg border border-base-content/10 bg-base-200/45 p-0.5">
              {onCheckUpdates && (
                <button
                  type="button"
                  data-testid="check-mod-updates"
                  aria-label={t('toolbar.check_updates')}
                  className="btn btn-ghost btn-xs btn-square h-7 w-7 text-base-content/75 hover:bg-base-content/8 hover:text-base-content"
                  onClick={onCheckUpdates}
                  disabled={isCheckingUpdates || isOffline}
                  title={
                    isOffline ? t('toolbar.check_updates_offline') : t('toolbar.check_updates')
                  }
                >
                  {isCheckingUpdates ? (
                    <LoaderCircle size={14} className="animate-spin" aria-hidden="true" />
                  ) : (
                    <CloudDownload size={14} aria-hidden="true" />
                  )}
                </button>
              )}

              <button
                type="button"
                data-testid="add-folder"
                aria-label={t('toolbar.add_folder')}
                className="btn btn-ghost btn-xs btn-square h-7 w-7 text-base-content/75 hover:bg-base-content/8 hover:text-base-content"
                onClick={onCreateFolder}
                disabled={!canCreateFolder}
                title={t('toolbar.add_folder')}
              >
                <FolderPlus size={16} strokeWidth={2} aria-hidden="true" />
              </button>
            </div>
          )}

          <ReconcileWarningsButton />

          <div
            className="mx-0.5 hidden h-4 w-px shrink-0 bg-base-content/10 sm:block"
            aria-hidden="true"
          />

          <div ref={sortMenuRef} className="relative shrink-0">
            <button
              type="button"
              id="folder-sort"
              data-testid="folder-sort"
              aria-label={t('toolbar.sort_label')}
              aria-expanded={isSortOpen}
              aria-haspopup="listbox"
              onClick={() => setIsSortOpen((open) => !open)}
              className="btn btn-ghost h-8 w-28 justify-between border border-base-content/12 bg-base-100/45 px-2 text-xs font-medium normal-case text-base-content hover:border-base-content/20 hover:bg-base-100/65"
            >
              <span className="min-w-0 truncate">{t(selectedSortOption.labelKey)}</span>
              <ArrowUpDown size={14} className="shrink-0 text-base-content/45" aria-hidden="true" />
            </button>

            {isSortOpen && (
              <LiquidSurface
                liquidRole="overlay"
                className="absolute right-0 top-full z-[var(--workspace-layer-popover)] mt-2 w-48 rounded-xl shadow-xl"
                contentClassName="p-1"
              >
                <div role="listbox" aria-label={t('toolbar.sort_label')}>
                  {SORT_OPTIONS.map((option) => {
                    const isSelected = option.value === selectedSort;
                    return (
                      <button
                        key={option.value}
                        type="button"
                        role="option"
                        aria-selected={isSelected}
                        className={`flex min-h-9 w-full items-center rounded-lg px-2.5 text-left text-sm transition-colors ${
                          isSelected
                            ? 'bg-base-content/10 text-base-content'
                            : 'text-base-content/75 hover:bg-base-content/8 hover:text-base-content'
                        }`}
                        onClick={() => {
                          handleSortChange(option.value);
                          setIsSortOpen(false);
                        }}
                      >
                        {t(option.labelKey)}
                      </button>
                    );
                  })}
                </div>
              </LiquidSurface>
            )}
          </div>

          {!isMobile && (
            <div ref={viewMenuRef} className="folder-grid-view-controls relative shrink-0">
              {(() => {
                const ActiveIcon =
                  viewMode === 'list' ? List : viewMode === 'cards3d' ? Box : LayoutGrid;
                return (
                  <button
                    type="button"
                    data-testid="folder-view-switcher"
                    aria-label={t('toolbar.view_grid')}
                    aria-expanded={isViewOpen}
                    aria-haspopup="menu"
                    onClick={() => setIsViewOpen((open) => !open)}
                    className="btn btn-ghost btn-square h-8 w-8 border border-base-content/12 bg-base-100/45 text-base-content hover:border-base-content/20 hover:bg-base-100/65"
                  >
                    <ActiveIcon size={15} aria-hidden="true" />
                  </button>
                );
              })()}
              {isViewOpen && (
                <LiquidSurface
                  liquidRole="overlay"
                  className="absolute right-0 top-full z-[var(--workspace-layer-popover)] mt-2 w-40 rounded-xl shadow-xl"
                  contentClassName="p-1"
                >
                  <div role="menu" className="flex flex-col gap-0.5">
                    {(
                      [
                        { mode: 'grid', Icon: LayoutGrid, labelKey: 'toolbar.view_grid' },
                        { mode: 'list', Icon: List, labelKey: 'toolbar.view_list' },
                        { mode: 'cards3d', Icon: Box, labelKey: 'toolbar.view_cards3d' },
                      ] as const
                    ).map(({ mode, Icon, labelKey }) => (
                      <button
                        key={mode}
                        type="button"
                        role="menuitem"
                        data-testid={`view-${mode}`}
                        aria-pressed={viewMode === mode}
                        onClick={() => {
                          setViewMode(mode);
                          setIsViewOpen(false);
                        }}
                        className={`flex min-h-8 w-full items-center gap-2 rounded-lg px-2.5 text-left text-xs transition-colors ${
                          viewMode === mode
                            ? 'bg-primary/15 font-medium text-primary'
                            : 'text-base-content/75 hover:bg-base-content/8 hover:text-base-content'
                        }`}
                      >
                        <Icon size={14} aria-hidden="true" />
                        <span>{t(labelKey)}</span>
                      </button>
                    ))}
                  </div>
                </LiquidSurface>
              )}
            </div>
          )}
          {(onGenerateCovers || onCleanUpModFiles || onCleanEmptyFolders) && (
            <div ref={moreMenuRef} className="relative shrink-0">
              <button
                type="button"
                data-testid="folder-more-actions"
                aria-label={t('toolbar.more_actions', 'More actions')}
                title={t('toolbar.more_actions', 'More actions')}
                aria-expanded={isMoreOpen}
                aria-haspopup="menu"
                onClick={() => setIsMoreOpen((open) => !open)}
                className="btn btn-ghost btn-square h-8 w-8 border border-base-content/12 bg-base-100/45 text-base-content hover:border-base-content/20 hover:bg-base-100/65"
              >
                {isActionBusy ? (
                  <LoaderCircle size={15} className="animate-spin" aria-hidden="true" />
                ) : (
                  <MoreHorizontal size={15} aria-hidden="true" />
                )}
              </button>
              {isMoreOpen && (
                <LiquidSurface
                  liquidRole="overlay"
                  className="absolute right-0 top-full z-[var(--workspace-layer-popover)] mt-2 w-52 rounded-xl shadow-xl"
                  contentClassName="p-1"
                >
                  <div role="menu" className="flex flex-col gap-0.5">
                    {onGenerateCovers && (
                      <button
                        type="button"
                        role="menuitem"
                        data-testid="action-auto-generate-covers"
                        disabled={isActionBusy}
                        onClick={() => {
                          setIsMoreOpen(false);
                          onGenerateCovers();
                        }}
                        className="flex min-h-8 w-full items-center gap-2 rounded-lg px-2.5 text-left text-xs text-base-content/85 transition-colors hover:bg-base-content/8 hover:text-base-content disabled:opacity-50"
                      >
                        <Camera size={14} className="shrink-0 opacity-80" aria-hidden="true" />
                        <span>{t('toolbar.auto_generate_covers', 'Auto-Generate Covers')}</span>
                      </button>
                    )}
                    {onCleanUpModFiles && (
                      <button
                        type="button"
                        role="menuitem"
                        data-testid="action-clean-up-mod-files"
                        disabled={isActionBusy}
                        onClick={() => {
                          setIsMoreOpen(false);
                          onCleanUpModFiles();
                        }}
                        className="flex min-h-8 w-full items-center gap-2 rounded-lg px-2.5 text-left text-xs text-base-content/85 transition-colors hover:bg-base-content/8 hover:text-base-content disabled:opacity-50"
                      >
                        <Copy size={14} className="shrink-0 opacity-80" aria-hidden="true" />
                        <span>{t('toolbar.clean_up_mod_files', 'Clean Up Mod Files')}</span>
                      </button>
                    )}
                    {onCleanEmptyFolders && (
                      <button
                        type="button"
                        role="menuitem"
                        data-testid="action-clean-empty-folders"
                        disabled={isActionBusy}
                        onClick={() => {
                          setIsMoreOpen(false);
                          onCleanEmptyFolders();
                        }}
                        className="flex min-h-8 w-full items-center gap-2 rounded-lg px-2.5 text-left text-xs text-base-content/85 transition-colors hover:bg-base-content/8 hover:text-base-content disabled:opacity-50"
                      >
                        <FolderX size={14} className="shrink-0 opacity-80" aria-hidden="true" />
                        <span>{t('toolbar.clean_empty_folders', 'Clean Empty Folders')}</span>
                      </button>
                    )}
                  </div>
                </LiquidSurface>
              )}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
