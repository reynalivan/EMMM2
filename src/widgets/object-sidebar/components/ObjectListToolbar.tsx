/**
 * ObjectListToolbar — compact search bar + filter toggle + sync + create.
 * Category/Sort/Status filtering is fully delegated to FilterPanel.
 */

import { Search, FolderSync, Plus, SlidersHorizontal, X, Sparkles } from 'lucide-react';
import { useState, useMemo } from 'react';
import { useTranslation } from 'react-i18next';
import type { GameSchema, FilterDef, CategoryDef } from '@/entities/game-object';
import { useAppStore } from '@/app/store';
import FilterPanel from './FilterPanel';
import ObjectBulkActionBar from './ObjectBulkActionBar';

interface ToolbarProps {
  sidebarSearchQuery: string;
  onSearchChange: (query: string) => void;
  schema: GameSchema | undefined;
  selectedObjectType: string | null;
  onSelectObjectType: (type: string | null) => void;
  sortBy: 'name' | 'date' | 'rarity';
  onSortChange: (val: 'name' | 'date' | 'rarity') => void;
  isSyncing: boolean;
  onSync: () => void;
  onCreateNew: () => void;
  /** Per-category filters for FilterPanel */
  categoryFilters: FilterDef[];
  activeFilters: Record<string, string[]>;
  onFilterChange: (key: string, values: string[]) => void;
  onClearFilters: () => void;
  statusFilter: 'all' | 'enabled' | 'disabled';
  onStatusFilterChange: (val: 'all' | 'enabled' | 'disabled') => void;
  hasUpdatesOnly?: boolean;
  onHasUpdatesOnlyChange?: (val: boolean) => void;
  noPreviewsOnly?: boolean;
  onNoPreviewsOnlyChange?: (val: boolean) => void;
  noPreviewsCount?: number;
  displayedCount?: number;
  showFilterPanel: boolean;
  /** True when any file is dragged over the app */
  isDragging?: boolean;
  /** True when files are being specifically dragged over this toolbar zone */
  isActiveZone?: boolean;
  mutationsDisabled?: boolean;
  /** Bulk selection state and handlers */
  bulkSelect?: {
    isAnySelected: boolean;
    selectionCount: number;
    mutationsDisabled?: boolean;
    toggleDisabled?: boolean;
    onDelete: () => void;
    onPin: (pin: boolean) => void;
    onEnable: () => void;
    onDisable: () => void;
    onAddTags: () => void;
    onRemoveTags: () => void;
    onClassifyMatch: () => void;
    onFavorite: (fav: boolean) => void;
    onMarkSafe: (safe: boolean) => void;
    onClear: () => void;
  };
}

export default function ObjectListToolbar({
  sidebarSearchQuery,
  onSearchChange,
  schema,
  selectedObjectType,
  onSelectObjectType,
  sortBy,
  onSortChange,
  isSyncing,
  onSync,
  onCreateNew,
  categoryFilters,
  activeFilters,
  onFilterChange,
  onClearFilters,
  statusFilter,
  onStatusFilterChange,
  hasUpdatesOnly = false,
  onHasUpdatesOnlyChange,
  noPreviewsOnly = false,
  onNoPreviewsOnlyChange,
  noPreviewsCount,
  displayedCount,
  showFilterPanel,
  isDragging,
  isActiveZone,
  mutationsDisabled = false,
  bulkSelect,
}: ToolbarProps) {
  const { t } = useTranslation(['objects', 'layout']);
  const [filterOpen, setFilterOpen] = useState(false);
  const [isSearchActive, setIsSearchActive] = useState(false);

  /** Count of active filters for badge */
  const activeCount = useMemo(() => {
    const metaCount = Object.values(activeFilters).reduce((sum, arr) => sum + arr.length, 0);
    const statusActive = statusFilter !== 'all' ? 1 : 0;
    const categoryActive = selectedObjectType ? 1 : 0;
    const updatesActive = hasUpdatesOnly ? 1 : 0;
    const noPreviewsActive = noPreviewsOnly ? 1 : 0;
    return metaCount + statusActive + categoryActive + updatesActive + noPreviewsActive;
  }, [activeFilters, statusFilter, selectedObjectType, hasUpdatesOnly, noPreviewsOnly]);

  const categories: CategoryDef[] = schema?.categories ?? [];

  return (
    <>
      {/* Compact toolbar: Search + Filter + Sync + Create */}
      <div className="object-list-action-bar relative z-20 block w-full shrink-0 border-b border-base-content/8 bg-base-100">
        <div className="object-list-toolbar relative flex min-h-14 items-center gap-2 px-2.5 py-2">
          {/* Auto Organize drop overlay — slides in from top, solid on hover */}
          {isDragging && (
            <div
              className={`workspace-transient-enter absolute inset-0 z-20 flex items-center justify-center rounded-lg border-2 transition-[background-color,border-color,color] duration-150 ${
                isActiveZone
                  ? 'border border-primary/50 bg-base-300'
                  : 'border border-dashed border-base-300/60 bg-base-200'
              }`}
            >
              <div
                className={`flex items-center gap-2 ${isActiveZone ? 'text-primary' : 'text-base-content/55'}`}
              >
                <Sparkles size={20} />
                <span className="text-sm font-semibold">{t('toolbar.auto_organize')}</span>
              </div>
            </div>
          )}
          <div className="flex h-8 min-w-0 flex-1 items-center">
            {bulkSelect?.isAnySelected ? (
              <ObjectBulkActionBar count={bulkSelect.selectionCount} {...bulkSelect} />
            ) : (
              <label
                data-testid="object-list-search"
                className={`object-list-search group relative block h-8 max-w-full shrink-0 transition-[width] duration-150 ease-out ${
                  isSearchActive || sidebarSearchQuery ? 'is-expanded w-56' : 'w-8'
                }`}
              >
                <Search
                  size={14}
                  data-testid="object-list-search-icon"
                  aria-hidden="true"
                  className="pointer-events-none absolute left-3 top-1/2 z-10 -translate-y-1/2 text-base-content/55 transition-colors group-focus-within:text-primary"
                />
                <input
                  type="search"
                  placeholder={t('toolbar.search_placeholder')}
                  aria-label={t('toolbar.search_placeholder')}
                  className={`input input-sm h-8 w-full border-base-content/10 bg-base-200/50 pl-9 pr-2 text-sm placeholder:text-base-content/30 hover:border-base-content/15 focus:border-primary/40 focus:bg-base-100 ${
                    isSearchActive || sidebarSearchQuery
                      ? 'opacity-100'
                      : 'cursor-pointer border-transparent bg-transparent opacity-0'
                  }`}
                  value={sidebarSearchQuery}
                  onChange={(e) => onSearchChange(e.target.value)}
                  onFocus={() => setIsSearchActive(true)}
                  onBlur={() => setIsSearchActive(false)}
                />
              </label>
            )}
          </div>

          {/* Right-side buttons (hidden when bulk selection is active) */}
          {!bulkSelect?.isAnySelected && (
            <>
              {/* Filter toggle */}
              {showFilterPanel && (
                <button
                  className={`btn btn-sm btn-square relative transition-[background-color,border-color,color] duration-150 ${
                    filterOpen
                      ? 'btn-primary btn-outline'
                      : activeCount > 0
                        ? 'btn-ghost text-primary'
                        : 'btn-ghost text-base-content/50 hover:text-primary'
                  }`}
                  onClick={() => setFilterOpen((prev) => !prev)}
                  aria-pressed={filterOpen}
                  title={filterOpen ? t('toolbar.hide_filters') : t('toolbar.show_filters')}
                >
                  <SlidersHorizontal size={15} />
                  {activeCount > 0 && !filterOpen && (
                    <span className="absolute -top-1 -right-1 badge badge-xs badge-primary font-bold">
                      {activeCount}
                    </span>
                  )}
                </button>
              )}

              <button
                className={`btn btn-sm btn-square btn-ghost ${isSyncing ? 'animate-pulse motion-reduce:animate-none' : ''} text-base-content/50 hover:text-primary`}
                onClick={onSync}
                title={t('toolbar.auto_reorganize')}
                disabled={isSyncing || mutationsDisabled}
              >
                <FolderSync size={16} />
              </button>
              <button
                className="btn btn-sm btn-square btn-ghost text-base-content/50 hover:text-primary"
                onClick={onCreateNew}
                title={t('toolbar.create_new')}
                disabled={mutationsDisabled}
              >
                <Plus size={16} />
              </button>
            </>
          )}
        </div>
      </div>

      {/* Filter panel — collapsible, with category + sort + status + metadata */}
      {showFilterPanel && filterOpen && (
        <FilterPanel
          filters={categoryFilters}
          activeFilters={activeFilters}
          onFilterChange={onFilterChange}
          onClearAll={onClearFilters}
          statusFilter={statusFilter}
          onStatusFilterChange={onStatusFilterChange}
          hasUpdatesOnly={hasUpdatesOnly}
          onHasUpdatesOnlyChange={onHasUpdatesOnlyChange}
          noPreviewsOnly={noPreviewsOnly}
          onNoPreviewsOnlyChange={onNoPreviewsOnlyChange}
          noPreviewsCount={noPreviewsCount}
          displayedCount={displayedCount}
          categories={categories}
          selectedCategory={selectedObjectType}
          onSelectCategory={onSelectObjectType}
          sortBy={sortBy}
          onSortChange={onSortChange}
        />
      )}

      {/* Active filter chips summary — visible when panel is closed but filters active */}
      {showFilterPanel && !filterOpen && activeCount > 0 && (
        <div className="px-2 py-1 border-b border-base-300/20 flex flex-wrap items-center gap-1">
          {selectedObjectType && (
            <span
              className="badge badge-sm badge-accent gap-1 cursor-pointer hover:badge-error transition-colors"
              onClick={() => onSelectObjectType(null)}
              title={`${t('toolbar.filter_category', { category: selectedObjectType })} — ${t('toolbar.click_to_clear')}`}
            >
              <span className="text-xs">{selectedObjectType}</span>
              <X size={12} />
            </span>
          )}
          {Object.entries(activeFilters)
            .filter(([, vals]) => vals.length > 0)
            .map(([key, vals]) => {
              const filterDef = categoryFilters.find((f) => f.key === key);
              const label = filterDef?.label ?? key;
              return vals.map((val) => (
                <span
                  key={`${key}-${val}`}
                  className="badge badge-sm badge-primary gap-1 cursor-pointer hover:badge-error transition-colors"
                  onClick={() =>
                    onFilterChange(
                      key,
                      vals.filter((v) => v !== val),
                    )
                  }
                  title={`${t('toolbar.filter_meta', { label, value: val })} — ${t('toolbar.click_to_remove')}`}
                >
                  <span className="max-w-20 truncate text-xs">{val}</span>
                  <X size={12} />
                </span>
              ));
            })}
          {statusFilter !== 'all' && (
            <span
              className={`badge badge-sm gap-1 cursor-pointer hover:badge-error transition-colors ${
                statusFilter === 'enabled' ? 'badge-success' : 'badge-warning'
              }`}
              onClick={() => onStatusFilterChange('all')}
              title={`${t('toolbar.filter_status', { status: statusFilter })} — ${t('toolbar.click_to_clear')}`}
            >
              <span className="text-xs">
                {statusFilter === 'enabled'
                  ? t('filter.status_active')
                  : t('filter.status_disabled')}
              </span>
              <X size={12} />
            </span>
          )}
          {hasUpdatesOnly && onHasUpdatesOnlyChange && (
            <span
              className="badge badge-sm badge-info gap-1 cursor-pointer hover:badge-error transition-colors"
              onClick={() => onHasUpdatesOnlyChange(false)}
              title={`${t('toolbar.filter_has_updates')} — ${t('toolbar.click_to_clear')}`}
            >
              <span className="text-xs">{t('toolbar.filter_has_updates')}</span>
              <X size={12} />
            </span>
          )}
          {noPreviewsOnly && onNoPreviewsOnlyChange && (
            <>
              <span
                className="badge badge-sm badge-warning gap-1 cursor-pointer hover:badge-error transition-colors"
                onClick={() => onNoPreviewsOnlyChange(false)}
                title={`${t('toolbar.filter_no_previews')} — ${t('toolbar.click_to_clear')}`}
              >
                <span className="text-xs">{t('toolbar.filter_no_previews')}</span>
                <X size={12} />
              </span>
              <button
                type="button"
                className="link link-primary text-[11px]"
                onClick={() => useAppStore.getState().setWorkspaceView('discover')}
              >
                {t('toolbar.backfill_previews_link')}
              </button>
            </>
          )}
          <button
            className="ml-1 text-xs text-base-content/60 transition-colors hover:text-error"
            onClick={() => {
              onClearFilters();
              onSelectObjectType(null);
              onStatusFilterChange('all');
              onHasUpdatesOnlyChange?.(false);
              onNoPreviewsOnlyChange?.(false);
            }}
            title={t('states.clear_filters')}
          >
            {t('toolbar.clear_all')}
          </button>
        </div>
      )}
    </>
  );
}
