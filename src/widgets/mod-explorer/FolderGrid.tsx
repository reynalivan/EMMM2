import {
  Suspense,
  lazy,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from 'react';
import { useTranslation } from 'react-i18next';
import {
  getObjectSingleSelect,
  setObjectSingleSelect,
  subscribeObjectSingleSelect,
} from '@/shared/lib/singleSelectPreference';
import { openConflictModal, ResourceDedupeModal } from '@/features/conflict-report';
import { commands } from '@/shared/api/tauri/bindings';
import type { EmptyModFolderEntry } from '@/shared/api/tauri/bindings.gen';
import { CleanEmptyFoldersDialog } from './modals/CleanEmptyFoldersDialog';
import { useAppStore } from '@/app/store';
import { useActiveGame } from '@/entities/game';
import { useCheckModUpdates, useModUpdates } from '@/entities/mod';
import { normalizeSkinOptions } from '@/entities/game-object';
import { useSettings } from '@/entities/settings';
import type { WorkspaceExplorerNode } from '@/entities/workspace';
import { useWebGpuAvailability } from '@/features/mod-3d-viewer/@x/widgets';

const LiveMod3dViewport = lazy(() =>
  import('@/features/mod-3d-viewer').then((m) => ({ default: m.LiveMod3dViewport })),
);
const LightingStudioModal = lazy(() =>
  import('@/features/mod-3d-viewer').then((m) => ({ default: m.LightingStudioModal })),
);
const BatchCoverGeneratorModal = lazy(() =>
  import('@/features/mod-3d-viewer').then((m) => ({ default: m.BatchCoverGeneratorModal })),
);
import { fetchGameModTargets, type GameModTarget } from '@/shared/lib/fetchGameModTargets';
import { normalizeWorkspacePath } from '@/features/workspace-runtime';
import { formatAppError } from '@/shared/lib/appError';
import { useOnlineStatus } from '@/shared/lib/hooks/useOnlineStatus';
import { toast } from '@/shared/ui/toast';
import { useBatchCropSelection } from './hooks/useBatchCropSelection';
import { useFolderGridStudio } from './hooks/useFolderGridStudio';
import { SkinFilterBar } from './components/SkinFilterBar';
import { FolderGridSelectionModals } from './modals/FolderGridSelectionModals';
import FolderGridToolbar from './components/FolderGridToolbar';
import FolderGridBanners from './components/FolderGridBanners';
import FolderGridModals from './modals/FolderGridModals';
import DragOverlay from './components/DragOverlay';
import BulkProgressBar from './components/BulkProgressBar';
import BulkActionBar from './components/BulkActionBar';
import { useFolderGrid } from './hooks/useFolderGrid';
import { cn } from '../../shared/lib/utils';
import { useFolderGridViewModel } from './hooks/useFolderGridViewModel';
import FolderGridStateViews from './components/FolderGridStateViews';
import FolderGridContent from './components/FolderGridContent';
import FolderGridFooter from './components/FolderGridFooter';
import FolderGridSyncToast from './components/FolderGridSyncToast';
import { useFolderGridShortcuts } from './hooks/useFolderGridShortcuts';

export default function FolderGrid() {
  const rootRef = useRef<HTMLDivElement>(null);
  const chromeRef = useRef<HTMLDivElement>(null);
  const activeGameIdFromStore = useAppStore((state) => state.activeGameId);
  const { settings } = useSettings();
  const [filterUpdatesOnly, setFilterUpdatesOnly] = useState(false);
  const [filterEnabledOnly, setFilterEnabledOnly] = useState(false);
  const [skinFilter, setSkinFilter] = useState<string>('__all__');
  const [exportPackOpen, setExportPackOpen] = useState(false);
  const [mergeModsOpen, setMergeModsOpen] = useState(false);
  const [coverModalOpen, setCoverModalOpen] = useState(false);
  const [dedupeModalOpen, setDedupeModalOpen] = useState(false);
  const [toolTargets, setToolTargets] = useState<GameModTarget[]>([]);
  const [isToolbarActionBusy, setIsToolbarActionBusy] = useState(false);
  const [emptyFolders, setEmptyFolders] = useState<EmptyModFolderEntry[]>([]);
  const [emptyFoldersOpen, setEmptyFoldersOpen] = useState(false);
  const [isCleaningEmpty, setIsCleaningEmpty] = useState(false);
  const safeModeActive = Boolean(
    activeGameIdFromStore && settings?.safety?.runtime_safe_mode_by_game?.[activeGameIdFromStore],
  );
  const batchCrop = useBatchCropSelection({
    activeGameId: activeGameIdFromStore,
    safeModeActive,
  });
  const { data: modUpdates = [] } = useModUpdates(activeGameIdFromStore);
  const updatePathSet = useMemo(() => {
    const set = new Set<string>();
    for (const item of modUpdates ?? []) {
      if (item.status !== 'available') continue;
      if (safeModeActive && !item.is_safe) continue;
      set.add(normalizeWorkspacePath(item.folder_path));
    }
    return set;
  }, [modUpdates, safeModeActive]);
  const displayFilter = useCallback(
    (folders: WorkspaceExplorerNode[], ancestorDisabled: string | null) => {
      let next = filterUpdatesOnly
        ? folders.filter((folder) => updatePathSet.has(normalizeWorkspacePath(folder.path)))
        : folders;
      if (filterEnabledOnly) {
        next = next.filter((folder) => !ancestorDisabled && folder.is_enabled);
      }
      if (skinFilter === '__shared__') {
        next = next.filter((folder) => !folder.target_skin?.trim());
      } else if (skinFilter !== '__all__') {
        const target = skinFilter.toLowerCase();
        next = next.filter((folder) => folder.target_skin?.trim().toLowerCase() === target);
      }
      return next;
    },
    [filterEnabledOnly, filterUpdatesOnly, skinFilter, updatePathSet],
  );
  const folderGrid = useFolderGrid(rootRef, displayFilter);
  const {
    previousFolders,
    hasMorePreviousFolders,
    isLoadingMorePreviousFolders,
    loadMorePreviousFolders,
    setIsPreviousFolderMenuOpen,
    setPreviousFolderSearch,
    sortedFolders,
    displayedFolders,
    totalMatching,
    displayedMatching,
    hasSelectedFolderConflict,
    isLoading,
    isRefreshing,
    isError,
    error,
    selfDisplayMode,
    selfIsMod,
    selfIsEnabled,
    selfIsEffectivelyActive,
    selfReasons,
    sourceUnavailableMessage,
    recoveryStatus,
    isMobile,
    currentPath,
    explorerSearchQuery,
    isExplorerSearchPending,
    sortField,
    sortOrder,
    setSortField,
    setSortOrder,
    viewMode,
    handleNavigate,
    handleNavigateToSibling,
    handleBreadcrumbClick,
    handleGoHome,
    setMobilePane,
    setViewMode,
    setExplorerSearch,
    handleKeyDown,
    selectedCount,
    selectAllMatching,
    clearGridSelection,
    handleToggleSelf,
    isCreateFolderOpen,
    isCreatingFolder,
    openCreateFolderDialog,
    closeCreateFolderDialog,
    handleCreateFolder,
    handleMoveToObject,
    moveDialog,
    closeMoveDialog,
    objects,
    ancestorDisabledBy,
    openEnableParentDialog,
    deleteConfirm,
    setDeleteConfirm,
    handleDeleteConfirm,
    isPreviewOpen,
    togglePreview,
    bulkTagOpen,
    setBulkTagOpen,
    handleBulkTagSubmit,
    bulkDeleteConfirm,
    setBulkDeleteConfirm,
    handleBulkToggle,
    handleBulkTagRequest,
    handleBulkDeleteRequest,
    handleBulkDeleteConfirm,
    handleBulkFavorite,
    handleBulkSafe,
    handleBulkPin,
    handleBulkMoveToObject,
    handleBulkMoveSubmit,
    bulkMovePaths,
    clearBulkMovePaths,
    bulkMutationPending,
    activeContextDialog,
    handleActiveContextCancel,
    handleActiveContextSubmit,
    isDragging,
    hoveredImageTargetPath,
    handleImportFiles,
  } = folderGrid;

  const isFlatModRoot = selfDisplayMode === 'flat_mod' || selfIsMod;
  const { t } = useTranslation(['grid']);
  const isOffline = !useOnlineStatus();
  const {
    activeGameId,
    visibleFolders,
    conflictPathSet,
    folderConflictScopes,
    activePane,
    setActivePane,
    isIgnoreManagementOpen,
    setIsIgnoreManagementOpen,
    workspaceSourceUnavailableMessage,
    mutationsDisabled,
  } = useFolderGridViewModel({ sortedFolders, sourceUnavailableMessage, recoveryStatus });
  const effectiveMutationsDisabled =
    mutationsDisabled ||
    bulkMutationPending ||
    isExplorerSearchPending ||
    hasSelectedFolderConflict;

  const { activeGame } = useActiveGame();
  const webGpuAvailable = useWebGpuAvailability();
  const {
    studioFolder,
    setStudioFolder,
    snapshotUrls,
    lightingConfig,
    setLightingConfig,
    setStudioToggleVars,
    activeProfileId,
    studioScene,
    handleSnapshotResolved,
  } = useFolderGridStudio({
    activeGameId,
    gameType: activeGame?.game_type,
    viewMode,
    safeModeActive,
  });
  const checkModUpdates = useCheckModUpdates(activeGameId);
  const currentOwnerObjectId = useMemo(() => {
    const firstWithOwner = visibleFolders.find((folder) => Boolean(folder.owner_object_id));
    return firstWithOwner?.owner_object_id ?? null;
  }, [visibleFolders]);
  const [singleSelect, setSingleSelect] = useState(false);
  useEffect(() => {
    setSingleSelect(getObjectSingleSelect(activeGameId, currentOwnerObjectId));
    return subscribeObjectSingleSelect(activeGameId, currentOwnerObjectId, setSingleSelect);
  }, [activeGameId, currentOwnerObjectId]);
  const handleToggleSingleSelect = useCallback(() => {
    if (!activeGameId || !currentOwnerObjectId) return;
    setSingleSelect((prev) => {
      const next = !prev;
      setObjectSingleSelect(activeGameId, currentOwnerObjectId, next);
      return next;
    });
  }, [activeGameId, currentOwnerObjectId]);
  const handleToggleFolderWithMode = useCallback(
    (folder: WorkspaceExplorerNode) => {
      if (singleSelect && !folder.is_enabled && folder.capabilities.can_enable_only_this) {
        folderGrid.handleEnableOnlyThis(folder);
        return;
      }
      folderGrid.handleToggleEnabledGuarded(folder);
    },
    [folderGrid, singleSelect],
  );
  const availableSkins = useMemo(() => {
    const owningObject = currentOwnerObjectId
      ? objects.find((obj) => obj.id === currentOwnerObjectId)
      : undefined;
    return normalizeSkinOptions(
      owningObject?.custom_skins,
      visibleFolders.map((folder) => folder.target_skin),
      false,
    );
  }, [currentOwnerObjectId, objects, visibleFolders]);
  const folderPathKey = Array.isArray(currentPath)
    ? currentPath.join('/')
    : String(currentPath ?? '');
  useEffect(() => {
    setSkinFilter('__all__');
  }, [folderPathKey]);
  const folderUpdateCount = useMemo(
    () =>
      visibleFolders.filter((folder) => updatePathSet.has(normalizeWorkspacePath(folder.path)))
        .length,
    [updatePathSet, visibleFolders],
  );
  const activeSkinFilter =
    skinFilter === '__all__' ||
    skinFilter === '__shared__' ||
    availableSkins.some((name) => name.toLowerCase() === skinFilter.toLowerCase())
      ? skinFilter
      : '__all__';
  const hasClientFilter = filterUpdatesOnly || filterEnabledOnly || activeSkinFilter !== '__all__';
  const handleClearClientFilters = useCallback(() => {
    setFilterUpdatesOnly(false);
    setFilterEnabledOnly(false);
    setSkinFilter('__all__');
  }, []);
  const handleCheckModUpdates = () => {
    if (!activeGameId || isOffline || checkModUpdates.isPending) return;
    checkModUpdates.mutate(
      { force: true },
      {
        onSuccess: (summary) => {
          if (summary.updates_found > 0) {
            toast.info(t('grid:toolbar.updates_found_toast', { count: summary.updates_found }));
          } else {
            toast.success(t('grid:toolbar.updates_up_to_date'));
          }
        },
        onError: (err) => {
          toast.error(t('grid:toolbar.updates_check_failed', { error: formatAppError(err) }));
        },
      },
    );
  };

  useLayoutEffect(() => {
    const root = rootRef.current;
    const chrome = chromeRef.current;
    if (!root || !chrome) return;

    const syncChromeInset = () => {
      root.style.setProperty('--folder-grid-chrome-height', `${chrome.offsetHeight}px`);
    };

    syncChromeInset();
    const observer = new ResizeObserver(syncChromeInset);
    observer.observe(chrome);
    return () => observer.disconnect();
  }, []);

  const needsSelectedPaths = exportPackOpen || mergeModsOpen || batchCrop.open;
  const { isPathSelected } = folderGrid;
  const selectedModalPaths = useMemo(
    () =>
      needsSelectedPaths
        ? visibleFolders
            .filter((folder) => isPathSelected(folder.path))
            .map((folder) => folder.path)
        : [],
    [isPathSelected, needsSelectedPaths, visibleFolders],
  );

  const existingFolderNames = useMemo(
    () => (isCreateFolderOpen ? (folderGrid.rawFolders?.map((folder) => folder.name) ?? []) : []),
    [folderGrid.rawFolders, isCreateFolderOpen],
  );

  const handleGridKeyDown = useFolderGridShortcuts({
    activePane,
    activeGameId,
    currentPath,
    selectedCount,
    effectiveMutationsDisabled,
    focusedId: folderGrid.focusedId,
    displayedFolders,
    clearGridSelection,
    handleBulkDeleteRequest,
    handleImportFiles,
    handleToggleFolder: handleToggleFolderWithMode,
    handleNavigationKeyDown: handleKeyDown,
    t,
  });

  return (
    <div
      ref={rootRef}
      data-testid="folder-grid"
      className={cn(
        'folder-grid-container relative flex h-full min-h-0 min-w-0 flex-col bg-transparent outline-none transition-shadow duration-200',
        activePane === 'folderGrid' && 'ring-1 ring-inset ring-primary/20',
      )}
      onKeyDown={handleGridKeyDown}
      tabIndex={-1}
      onFocus={(e) => {
        if (!e.defaultPrevented) setActivePane('folderGrid');
      }}
    >
      <div ref={chromeRef} className="shrink-0">
        <FolderGridToolbar
          isMobile={isMobile}
          currentPath={currentPath}
          handleBreadcrumbClick={handleBreadcrumbClick}
          previousFolderItems={previousFolders}
          hasMorePreviousFolders={hasMorePreviousFolders}
          isLoadingMorePreviousFolders={isLoadingMorePreviousFolders}
          loadMorePreviousFolders={loadMorePreviousFolders}
          handleNavigate={handleNavigate}
          handleNavigateToSibling={handleNavigateToSibling}
          onPreviousFolderOpenChange={setIsPreviousFolderMenuOpen}
          onPreviousFolderSearchChange={setPreviousFolderSearch}
          handleGoHome={handleGoHome}
          setMobilePane={setMobilePane}
          sortField={sortField}
          sortOrder={sortOrder}
          setSortField={setSortField}
          setSortOrder={setSortOrder}
          viewMode={viewMode}
          setViewMode={setViewMode}
          explorerSearchQuery={explorerSearchQuery}
          setExplorerSearch={setExplorerSearch}
          canCreateFolder={!effectiveMutationsDisabled && folderGrid.currentFolderPath !== null}
          onCreateFolder={openCreateFolderDialog}
          isRefreshing={isRefreshing}
          filterEnabledOnly={filterEnabledOnly}
          onToggleFilterEnabled={() => setFilterEnabledOnly((prev) => !prev)}
          singleSelect={singleSelect}
          onToggleSingleSelect={currentOwnerObjectId ? handleToggleSingleSelect : undefined}
          updateCount={folderUpdateCount}
          filterUpdatesOnly={filterUpdatesOnly}
          onToggleFilterUpdates={() => setFilterUpdatesOnly((prev) => !prev)}
          onCheckUpdates={handleCheckModUpdates}
          isCheckingUpdates={checkModUpdates.isPending}
          onGenerateCovers={
            activeGameId
              ? () => {
                  setIsToolbarActionBusy(true);
                  void fetchGameModTargets(activeGameId)
                    .then((targets) => {
                      if (targets.length === 0) {
                        toast.info('No mods found for this game yet.');
                        return;
                      }
                      setToolTargets(targets);
                      setCoverModalOpen(true);
                    })
                    .catch((err) => toast.error(formatAppError(err)))
                    .finally(() => setIsToolbarActionBusy(false));
                }
              : undefined
          }
          onCleanUpModFiles={
            activeGameId
              ? () => {
                  setIsToolbarActionBusy(true);
                  void fetchGameModTargets(activeGameId)
                    .then((targets) => {
                      if (targets.length === 0) {
                        toast.info('No mods found for this game yet.');
                        return;
                      }
                      setToolTargets(targets);
                      setDedupeModalOpen(true);
                    })
                    .catch((err) => toast.error(formatAppError(err)))
                    .finally(() => setIsToolbarActionBusy(false));
                }
              : undefined
          }
          onCleanEmptyFolders={
            activeGameId
              ? () => {
                  setIsToolbarActionBusy(true);
                  void commands
                    .scanEmptyModFolders(activeGameId)
                    .then((found) => {
                      if (found.length === 0) {
                        toast.info('No empty mod folders found.');
                        return;
                      }
                      setEmptyFolders(found);
                      setEmptyFoldersOpen(true);
                    })
                    .catch((err) => toast.error(formatAppError(err)))
                    .finally(() => setIsToolbarActionBusy(false));
                }
              : undefined
          }
          isActionBusy={isToolbarActionBusy}
          isOffline={isOffline}
        />
        <SkinFilterBar
          availableSkins={availableSkins}
          activeSkinFilter={activeSkinFilter}
          onSelectSkin={setSkinFilter}
        />
      </div>

      <FolderGridBanners
        isLoading={isLoading}
        isError={isError}
        isFlatModRoot={isFlatModRoot}
        selfIsEnabled={selfIsEffectivelyActive || selfIsEnabled}
        selfReasons={selfReasons}
        isMobile={isMobile}
        isPreviewOpen={isPreviewOpen}
        setMobilePane={setMobilePane}
        togglePreview={togglePreview}
        handleToggleSelf={handleToggleSelf}
        ancestorDisabledBy={ancestorDisabledBy}
        currentPath={currentPath}
        onOpenEnableParentDialog={openEnableParentDialog}
        diskSourceUnavailableMessage={workspaceSourceUnavailableMessage}
        mutationsDisabled={effectiveMutationsDisabled}
      />

      <FolderGridStateViews
        isLoading={isLoading}
        isError={isError}
        error={error}
        visibleCount={displayedFolders.length}
        isFlatModRoot={isFlatModRoot}
        viewMode={viewMode}
        isMobile={isMobile}
        explorerSearchQuery={explorerSearchQuery}
        hasClientFilter={hasClientFilter}
        onClearClientFilters={handleClearClientFilters}
        currentPath={currentPath}
        setExplorerSearch={setExplorerSearch}
        handleBreadcrumbClick={handleBreadcrumbClick}
        handleImportFiles={handleImportFiles}
      />

      <FolderGridContent
        model={folderGrid}
        visibleFolders={displayedFolders}
        conflictPathSet={conflictPathSet}
        updatePathSet={updatePathSet}
        folderConflictScopes={folderConflictScopes}
        mutationsDisabled={effectiveMutationsDisabled}
        switchDisabled={mutationsDisabled}
        onSelectAll={hasClientFilter ? undefined : selectAllMatching}
        onToggleEnabled={handleToggleFolderWithMode}
        onInspectConflicts={(folder) => openConflictModal(folder.path)}
        safeModeActive={safeModeActive}
        webGpuAvailable={webGpuAvailable}
        snapshotUrls={snapshotUrls}
        renderLiveCard3d={(folder) => (
          <Suspense fallback={null}>
            <LiveMod3dViewport
              gameId={activeGameId}
              folderPath={folder.path}
              title={folder.display_name || folder.name}
              thumbnailPath={folder.thumbnail_path}
              profileId={activeProfileId}
              config={lightingConfig}
              onSnapshotResolved={handleSnapshotResolved}
            />
          </Suspense>
        )}
        onOpenStudio={(folder) => setStudioFolder(folder)}
      />

      {studioFolder && !safeModeActive && (
        <Suspense fallback={null}>
          <LightingStudioModal
            open
            gameId={activeGameId}
            folderPath={studioFolder.path}
            payload={studioScene.payload}
            isLoading={studioScene.isLoading}
            warnings={studioScene.warnings}
            initialConfig={lightingConfig}
            onConfigChange={setLightingConfig}
            onToggleVarsChange={setStudioToggleVars}
            onFaceImported={studioScene.reload}
            onClose={() => setStudioFolder(null)}
          />
        </Suspense>
      )}

      <div className="pointer-events-none absolute inset-x-0 bottom-0 z-20 flex items-end justify-between gap-2 px-4 pb-2">
        <FolderGridFooter
          visibleCount={
            hasClientFilter ? displayedFolders.length : (displayedMatching ?? totalMatching)
          }
        />
      </div>

      <FolderGridSyncToast recoveryStatus={recoveryStatus} />

      <FolderGridModals
        moveDialog={moveDialog}
        closeMoveDialog={() => {
          clearBulkMovePaths();
          closeMoveDialog();
        }}
        handleMoveToObject={handleMoveToObject}
        deleteConfirm={deleteConfirm}
        setDeleteConfirm={setDeleteConfirm}
        handleDeleteConfirm={handleDeleteConfirm}
        bulkDeleteConfirm={bulkDeleteConfirm}
        setBulkDeleteConfirm={setBulkDeleteConfirm}
        handleBulkDeleteConfirm={handleBulkDeleteConfirm}
        bulkTagOpen={bulkTagOpen}
        setBulkTagOpen={setBulkTagOpen}
        handleBulkTagSubmit={handleBulkTagSubmit}
        selectionCount={selectedCount}
        bulkMovePaths={bulkMovePaths}
        handleBulkMoveSubmit={handleBulkMoveSubmit}
        clearBulkMovePaths={clearBulkMovePaths}
        isIgnoreManagementOpen={isIgnoreManagementOpen}
        setIsIgnoreManagementOpen={setIsIgnoreManagementOpen}
        activeContextDialog={activeContextDialog}
        handleActiveContextCancel={handleActiveContextCancel}
        handleActiveContextSubmit={handleActiveContextSubmit}
        currentPath={typeof currentPath === 'string' ? currentPath : undefined}
        objects={objects}
        createFolderOpen={isCreateFolderOpen}
        existingFolderNames={existingFolderNames}
        isCreatingFolder={isCreatingFolder}
        closeCreateFolderDialog={closeCreateFolderDialog}
        handleCreateFolder={handleCreateFolder}
      />

      <BulkProgressBar />

      <BulkActionBar
        count={selectedCount}
        onClear={clearGridSelection}
        onToggle={handleBulkToggle}
        onDelete={handleBulkDeleteRequest}
        onPin={handleBulkPin}
        onFavorite={handleBulkFavorite}
        onMarkSafe={handleBulkSafe}
        onUpdateInfo={handleBulkTagRequest}
        onMoveToObject={handleBulkMoveToObject}
        onExportSelected={activeGameId ? () => setExportPackOpen(true) : undefined}
        onMergeSelected={activeGameId ? () => setMergeModsOpen(true) : undefined}
        onBatchCropSelected={
          activeGameId && !batchCrop.isPreparing
            ? () =>
                void batchCrop.openForFolders(
                  visibleFolders.filter((folder) => folderGrid.isPathSelected(folder.path)),
                )
            : undefined
        }
        mutationsDisabled={effectiveMutationsDisabled}
        toggleDisabled={mutationsDisabled || isExplorerSearchPending || hasSelectedFolderConflict}
      />

      <FolderGridSelectionModals
        activeGameId={activeGameId}
        selectedPaths={selectedModalPaths}
        currentPath={currentPath}
        exportPackOpen={exportPackOpen}
        onCloseExportPack={() => setExportPackOpen(false)}
        mergeModsOpen={mergeModsOpen}
        onCloseMergeMods={() => setMergeModsOpen(false)}
        batchCrop={batchCrop}
      />

      {coverModalOpen && (
        <Suspense fallback={null}>
          <BatchCoverGeneratorModal
            open={coverModalOpen}
            gameId={activeGameId}
            gameType={settings?.games?.find((g) => g.id === activeGameId)?.game_type ?? null}
            targets={toolTargets}
            onClose={() => setCoverModalOpen(false)}
          />
        </Suspense>
      )}

      {dedupeModalOpen && (
        <ResourceDedupeModal
          open={dedupeModalOpen}
          gameId={activeGameId}
          targets={toolTargets}
          onClose={() => setDedupeModalOpen(false)}
        />
      )}

      {emptyFoldersOpen && (
        <CleanEmptyFoldersDialog
          key={emptyFolders.map((e) => e.path).join('|')}
          open={emptyFoldersOpen}
          entries={emptyFolders}
          isCleaning={isCleaningEmpty}
          onClose={() => setEmptyFoldersOpen(false)}
          onConfirm={(selectedPaths) => {
            if (!activeGameId || selectedPaths.length === 0) return;
            setIsCleaningEmpty(true);
            void commands
              .cleanEmptyModFolders(activeGameId, selectedPaths)
              .then((result) => {
                if (result.failed.length > 0) {
                  toast.warning(
                    `Removed ${result.deleted_paths.length} folder(s); ${result.failed.length} failed.`,
                  );
                } else {
                  toast.success(`Removed ${result.deleted_paths.length} empty folder(s).`);
                }
                setEmptyFoldersOpen(false);
                setEmptyFolders([]);
              })
              .catch((err) => toast.error(formatAppError(err)))
              .finally(() => setIsCleaningEmpty(false));
          }}
        />
      )}

      {/* Drag Overlay */}
      {isDragging && !hoveredImageTargetPath && <DragOverlay isDragging={isDragging} />}
    </div>
  );
}
