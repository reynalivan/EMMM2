import { useState, useRef, useMemo } from 'react';
import { useActiveConflicts, useIgnoredActiveModConflictGroupKeys } from '@/features/mod-runtime';
import { buildConflictModSetKey } from '@/features/conflict-report';
import { normalizeWorkspacePath } from '@/features/workspace-runtime';
import { useObjectListLogic } from './hooks/useObjectListLogic';
import { useFileDrop } from '../../shared/lib/hooks/useFileDrop';
import { useDragAutoScroll } from '../../shared/lib/hooks/useDragAutoScroll';
import ObjectListToolbar from './components/ObjectListToolbar';
import ObjectListContent, { type ContextMenuHandlerProps } from './components/ObjectListContent';
import { useObjectListDropZones } from './hooks/useObjectListDropZones';
import { useAppStore } from '@/app/store';
import { useSettings } from '@/entities/settings';
import { cn } from '../../shared/lib/utils';
import { useObjectListEffects } from './hooks/useObjectListEffects';
import ObjectListConflictBanner from './components/ObjectListConflictBanner';
import ObjectListDropIndicators from './components/ObjectListDropIndicators';
import ObjectListAuxiliaryModals from './modals/ObjectListAuxiliaryModals';
import { useObjectListBulkToolbarProps } from './hooks/useObjectListBulkToolbarProps';
import { useObjectListKeyboard } from './hooks/useObjectListKeyboard';
import ObjectListPrimaryModals from './modals/ObjectListPrimaryModals';
import ObjectListStates from './components/ObjectListStates';

export default function ObjectList() {
  const { state, filters, nav, virtualizer, modals, handlers, bulkSelect } = useObjectListLogic();

  const {
    objects,
    isLoading,
    isError,
    objectsErrorInfo,
    activeGame,
    isMobile,
    isSyncing,
    sourceAvailable,
  } = state;
  const activationBlocksMutations = useAppStore((store) => {
    if (!activeGame?.id) return false;
    const activation = store.gameActivationByGame?.[activeGame.id];
    return activation?.phase !== 'ready';
  });
  const switchDisabled = !sourceAvailable || activationBlocksMutations;
  const mutationsDisabled = switchDisabled || handlers.isObjectBulkSwitchPending;

  const {
    activeFilters,
    categoryFilters,
    schema,
    sortBy,
    setSortBy,
    statusFilter,
    setStatusFilter,
    hasUpdatesOnly,
    setHasUpdatesOnly,
    noPreviewsOnly,
    setNoPreviewsOnly,
    noPreviewsCount,
    displayedCount,
    handleFilterChange,
    handleClearFilters,
  } = filters;

  const {
    selectedObjectFolderPath,
    selectObject,
    selectedObjectType,
    setSelectedObjectType,
    sidebarSearchQuery,
    setSidebarSearch,
  } = nav;
  const {
    parentRef,
    rowVirtualizer,
    flatObjectItems,
    stickyPosition,
    selectedIndex,
    scrollToSelected,
  } = virtualizer;

  const { bulkTagModal, setBulkTagModal } = modals;

  const {
    handleDeleteObject,
    handleEdit,
    handlePin,
    handleMoveCategory,
    handleRevealInExplorer,
    handleEnableObject,
    handleDisableObject,
    handleDisableObjectMods,
    categoryNames,
    handleSync,
    handleBackgroundSync,
    handleSyncWithDb,
    handleDropOnItem,
    handleDropAutoOrganize,
    handleBulkDelete,
    handleBulkPin,
    handleBulkEnable,
    handleBulkDisable,
    handleBulkAddTags,
    handleBulkRemoveTags,
    handleBulkClassifyAndMatch,
    handleBulkFavorite,
    handleBulkSafe,
  } = handlers;

  const activeGameId = activeGame?.id ?? null;
  const { settings } = useSettings();
  const objectTools = useMemo(
    () => (settings?.external_tools?.custom_tools ?? []).filter((tool) => tool.scope === 'object'),
    [settings?.external_tools?.custom_tools],
  );

  const [createModalOpen, setCreateModalOpen] = useState(false);
  const [autoSetupOpen, setAutoSetupOpen] = useState(false);
  const [bulkDeleteConfirmOpen, setBulkDeleteConfirmOpen] = useState(false);
  const [pendingPaths, setPendingPaths] = useState<string[] | null>(null);

  const toolbarRef = useRef<HTMLDivElement>(null);
  const contentRef = useRef<HTMLDivElement>(null);
  const bottomRef = useRef<HTMLDivElement>(null);

  const {
    activeDropZone,
    hoveredItemId,
    tooltipTop,
    onDrop,
    handleDragOver,
    handleDragStateChange,
  } = useObjectListDropZones({
    activeGame,
    objects,
    toolbarRef,
    contentRef,
    bottomRef,
    handleDropOnItem,
    handleDropAutoOrganize,
    setPendingPaths,
    setCreateModalOpen,
  });

  const { isDragging, dragPosition } = useFileDrop({
    onDrop,
    onDragOver: handleDragOver,
    onDragStateChange: handleDragStateChange,
    enabled: !!activeGame && sourceAvailable,
  });

  useDragAutoScroll({
    containerRef: contentRef,
    dragPosition,
    speed: 8,
    threshold: 50,
  });

  useObjectListEffects({
    activeGameId,
    handleBackgroundSync,
    handleDropAutoOrganize,
  });

  const isEmpty = !isLoading && !isError && objects.length === 0;
  const hasNoGame = !activeGame;
  const showContent = !isLoading && !isError && !isEmpty && !hasNoGame;
  const showFilterPanel = !!activeGame;
  const conflictObjects = useMemo(() => objects.filter((o) => o.has_naming_conflict), [objects]);
  const activeConflictsQuery = useActiveConflicts();
  const ignoredGroupsQuery = useIgnoredActiveModConflictGroupKeys();
  const activeGameModPath = activeGame?.mod_path;
  const activeConflicts = activeConflictsQuery.data;
  const ignoredGroupKeys = ignoredGroupsQuery.data;
  const conflictingObjectPaths = useMemo(() => {
    const prefixes = new Set<string>();
    const conflicts = activeConflicts ?? [];
    if (conflicts.length === 0 || !activeGameModPath) {
      return prefixes;
    }
    const ignoredKeys = new Set(ignoredGroupKeys ?? []);
    const rootPrefix = `${normalizeWorkspacePath(activeGameModPath).toLocaleLowerCase()}/`;

    for (const conflict of conflicts) {
      if (conflict.mod_paths.length <= 1) continue;
      if (ignoredKeys.has(buildConflictModSetKey(conflict.mod_paths))) continue;

      for (const modPath of conflict.mod_paths) {
        const normalized = normalizeWorkspacePath(modPath).toLocaleLowerCase();
        const relative = normalized.startsWith(rootPrefix)
          ? normalized.slice(rootPrefix.length)
          : normalized;
        const parts = relative.split('/').filter(Boolean);
        let current = '';
        for (const part of parts) {
          current = current ? `${current}/${part}` : part;
          prefixes.add(current);
        }
      }
    }
    return prefixes;
  }, [activeConflicts, activeGameModPath, ignoredGroupKeys]);

  // ponytail: plain object, no memo. It is consumed by a component that already
  // re-renders with this one, so a stable identity bought nothing.
  const contextMenuProps: ContextMenuHandlerProps = {
    activeGameId,
    objectTools,
    isSyncing,
    categoryNames,
    handleEdit,
    handleSyncWithDb,
    handleDeleteObject,
    handlePin,
    handleMoveCategory,
    handleRevealInExplorer,
    handleEnableObject,
    handleDisableObject,
    handleDisableObjectMods,
  };

  const activePane = useAppStore((state) => state.activePane);
  const setActivePane = useAppStore((state) => state.setActivePane);

  const bulkSelectToolbarProps = useObjectListBulkToolbarProps({
    mutationsDisabled,
    switchDisabled,
    bulkSelect,
    setBulkTagModal,
    handleBulkDelete,
    handleBulkPin,
    handleBulkEnable,
    handleBulkDisable,
    handleBulkClassifyAndMatch,
    handleBulkFavorite,
    handleBulkSafe,
  });
  const keyboardHandlers = useObjectListKeyboard({
    activePane,
    mutationsDisabled,
    selectedObjectFolderPath,
    objects,
    bulkSelect,
    setActivePane,
    onRequestBulkDelete: () => setBulkDeleteConfirmOpen(true),
    handleDeleteObject,
  });

  return (
    <div
      data-testid="object-list-panel"
      className={cn(
        'object-list-panel flex h-full flex-col bg-base-100/50 pt-[var(--workspace-topbar-height)] relative outline-none transition-shadow duration-200',
        activePane === 'objectList' && 'ring-1 ring-inset ring-primary/20',
      )}
      tabIndex={-1}
      onFocus={keyboardHandlers.onFocus}
      onKeyDown={keyboardHandlers.onKeyDown}
    >
      <div ref={toolbarRef}>
        <ObjectListToolbar
          sidebarSearchQuery={sidebarSearchQuery}
          onSearchChange={setSidebarSearch}
          schema={schema}
          selectedObjectType={selectedObjectType}
          onSelectObjectType={setSelectedObjectType}
          sortBy={sortBy}
          onSortChange={setSortBy}
          isSyncing={isSyncing}
          onSync={handleSync}
          onCreateNew={() => setCreateModalOpen(true)}
          showFilterPanel={showFilterPanel}
          categoryFilters={categoryFilters}
          activeFilters={activeFilters}
          onFilterChange={handleFilterChange}
          onClearFilters={handleClearFilters}
          statusFilter={statusFilter}
          onStatusFilterChange={setStatusFilter}
          hasUpdatesOnly={hasUpdatesOnly}
          onHasUpdatesOnlyChange={setHasUpdatesOnly}
          noPreviewsOnly={noPreviewsOnly}
          onNoPreviewsOnlyChange={setNoPreviewsOnly}
          noPreviewsCount={noPreviewsCount}
          displayedCount={displayedCount}
          isDragging={isDragging}
          isActiveZone={activeDropZone === 'auto-organize'}
          mutationsDisabled={mutationsDisabled}
          bulkSelect={bulkSelectToolbarProps}
        />
      </div>

      <ObjectListConflictBanner conflictObjects={conflictObjects} />

      <ObjectListStates
        isLoading={isLoading}
        isError={isError}
        errorInfo={objectsErrorInfo}
        hasNoGame={hasNoGame}
        isEmpty={isEmpty}
        sidebarSearchQuery={sidebarSearchQuery}
        activeFilters={activeFilters}
        hasExtraFilters={Boolean(
          selectedObjectType || statusFilter !== 'all' || hasUpdatesOnly || noPreviewsOnly,
        )}
        onClearFilters={() => {
          handleClearFilters();
          setSelectedObjectType(null);
          setStatusFilter('all');
          setHasUpdatesOnly(false);
          setNoPreviewsOnly(false);
        }}
        onClearSearch={() => setSidebarSearch('')}
        onCreateNew={() => setCreateModalOpen(true)}
        onAutoSetup={() => setAutoSetupOpen(true)}
      />

      <div ref={contentRef} className={showContent ? 'flex-1 min-h-0 flex flex-col' : 'hidden'}>
        {showContent && (
          <ObjectListContent
            parentRef={parentRef}
            rowVirtualizer={rowVirtualizer}
            flatObjectItems={flatObjectItems}
            selectedObjectFolderPath={selectedObjectFolderPath}
            onSelectObject={selectObject}
            selectedObjectType={selectedObjectType}
            setSelectedObjectType={setSelectedObjectType}
            isMobile={isMobile}
            stickyPosition={stickyPosition as 'top' | 'bottom' | null}
            selectedIndex={selectedIndex}
            scrollToSelected={scrollToSelected}
            contextMenuProps={contextMenuProps}
            isDragging={isDragging}
            hoveredItemId={hoveredItemId}
            isBulkSelected={bulkSelect.isSelected}
            onToggleBulkSelect={bulkSelect.toggleSelection}
            mutationsDisabled={mutationsDisabled}
            switchDisabled={switchDisabled}
            isObjectSwitchPending={handlers.isObjectSwitchPending}
            getObjectPendingDesiredEnabled={handlers.getObjectPendingDesiredEnabled}
            conflictingObjectPaths={conflictingObjectPaths}
          />
        )}
      </div>

      <ObjectListDropIndicators
        isDragging={isDragging}
        activeDropZone={activeDropZone}
        hoveredItemId={hoveredItemId}
        tooltipTop={tooltipTop}
        objects={objects}
        selectedObjectType={selectedObjectType}
        objectCount={objects.length}
        onShowAll={() => setSelectedObjectType(null)}
        bottomRef={bottomRef}
      />

      <ObjectListPrimaryModals
        modals={modals}
        handlers={handlers}
        createModalOpen={createModalOpen}
        pendingPaths={pendingPaths}
        autoSetupOpen={autoSetupOpen}
        onCloseCreate={() => {
          setCreateModalOpen(false);
          setPendingPaths(null);
        }}
        onCloseAutoSetup={() => setAutoSetupOpen(false)}
      />

      <ObjectListAuxiliaryModals
        objects={objects}
        bulkTagModal={bulkTagModal}
        bulkDeleteConfirmOpen={bulkDeleteConfirmOpen}
        selectedIds={bulkSelect.selectedIds}
        onBulkAddTags={handleBulkAddTags}
        onBulkRemoveTags={handleBulkRemoveTags}
        onConfirmBulkDelete={() => {
          setBulkDeleteConfirmOpen(false);
          void handleBulkDelete(bulkSelect.selectedIds)
            .then(bulkSelect.clearSelection)
            .catch(() => undefined);
        }}
        onCancelBulkDelete={() => setBulkDeleteConfirmOpen(false)}
        onCloseBulkTagModal={() => setBulkTagModal({ open: false, mode: 'add' })}
        onClearBulkSelection={bulkSelect.clearSelection}
      />
    </div>
  );
}
