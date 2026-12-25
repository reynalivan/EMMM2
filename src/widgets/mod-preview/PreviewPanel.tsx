import { Suspense, lazy, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { Download } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useCheckModUpdates } from '@/entities/mod';
import { ModStudioStatusBadge } from '@/features/mod-studio';
import { useAppStore } from '@/app/store';
import GallerySection from './components/GallerySection';
import { ScreenshotCaptureControl } from './components/ScreenshotCaptureControl';
import PreviewCropModals from './components/PreviewCropModals';
import MetadataSection from './components/MetadataSection';
import IniEditorSection from './components/IniEditorSection';
import ModPreferencesSection from './components/ModPreferencesSection';
import ModHealthSection from './components/ModHealthSection';
import ModToolingSection from './components/ModToolingSection';
import ModUpdatesSection from './components/ModUpdatesSection';
import { useActiveGame } from '@/entities/game';
import { useSettingsValue } from '@/entities/settings';
import { usePreviewPanelState } from './hooks/usePreviewPanelState';
import { usePreviewPanelQueries } from './hooks/usePreviewPanelQueries';
import PreviewPanelModals from './components/PreviewPanelModals';
import { useSharedModActions } from '@/features/mod-runtime';
import { dispatchWorkspaceRuntimeEvent, useWorkspaceRuntime } from '@/features/workspace-runtime';
import { formatWorkspaceWarning } from '@/features/workspace-runtime';
import { useModPreferences } from './hooks/useModPreferences';
import { usePreviewActions } from './hooks/usePreviewActions';
import { usePreviewEffects } from './hooks/usePreviewEffects';
import PreviewEmptyState from './components/PreviewEmptyState';
import PreviewConfirmDialogs from './components/PreviewConfirmDialogs';
import PreviewHeader from './components/PreviewHeader';
import { openFolderConflictManagerDialog } from '@/features/workspace-runtime';
import PreviewFolderConflictState from './components/PreviewFolderConflictState';
import { PreviewErrorState, PreviewLoadingState } from './components/PreviewReadState';
import { useModHealth } from './hooks/useModHealth';
import { usePreviewVariantUrl } from '@/entities/mod';
import { toModHealthPanelData } from './utils/modHealthPresentation';
import { commands } from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { publishQueryScopes } from '@/shared/lib/queryRefresh';
import { toast } from '@/shared/ui/toast';
import {
  loadPersistedLightingConfig,
  resolveGameShaderProfileId,
  useMod3dScene,
  type Mod3dLightingConfig,
} from '@/features/mod-3d-viewer';

const LightingStudioModal = lazy(() =>
  import('@/features/mod-3d-viewer').then((m) => ({ default: m.LightingStudioModal })),
);

function useDebouncedSelection(value: string | null, delayMs: number): string | null {
  const [debounced, setDebounced] = useState<string | null>(value);
  useEffect(() => {
    if (value === debounced) return;
    if (value === null) {
      setDebounced(null);
      return;
    }
    const timer = window.setTimeout(() => setDebounced(value), delayMs);
    return () => window.clearTimeout(timer);
  }, [value, delayMs, debounced]);
  return debounced;
}

export default function PreviewPanel() {
  const { t } = useTranslation(['preview', 'common']);
  const setMobilePane = useAppStore((state) => state.setMobilePane);
  const runtime = useWorkspaceRuntime();
  const { activeGame } = useActiveGame();
  const { settings } = useSettingsValue();
  const safeModeActive = Boolean(
    activeGame?.id && settings?.safety?.runtime_safe_mode_by_game?.[activeGame.id],
  );
  const panelRef = useRef<HTMLDivElement>(null);
  const headerRef = useRef<HTMLDivElement>(null);
  const queryClient = useQueryClient();
  const [isCropModalOpen, setIsCropModalOpen] = useState(false);
  const [isBatchCropOpen, setIsBatchCropOpen] = useState(false);
  const [isStudioOpen, setIsStudioOpen] = useState(false);
  const [lightingConfig, setLightingConfig] = useState<Mod3dLightingConfig>(() =>
    loadPersistedLightingConfig(activeGame?.id ?? null),
  );
  const healthSectionRef = useRef<HTMLDivElement>(null);
  const updatesSectionRef = useRef<HTMLDivElement>(null);
  const checkModUpdatesMutation = useCheckModUpdates(activeGame?.id ?? null);

  useEffect(() => {
    setLightingConfig(loadPersistedLightingConfig(activeGame?.id ?? null));
  }, [activeGame?.id]);

  const {
    activePath,
    folderNameConflict,
    selectedFolder,
    previewSummary,
    resolvedTitle,
    resolvedSubtitle,
    sourceUnavailableMessage,
    isPreviewLoading,
    previewError,
    retryPreview,
    images,
    hiddenImagePaths,
    hasVisibleImages,
    showHiddenImages,
    setShowHiddenImages,
    currentImageIndex,
    setCurrentImageIndex,
    titleDraft,
    authorDraft,
    descriptionDraft,
    setTitleDraft,
    setAuthorDraft,
    setDescriptionDraft,
    isMetadataEditing,
    setMetadataEditing,
    metadataDirty,
    keyBindSections,
    rawFallbackFiles = [],
    openSectionIds,
    draftByField,
    fieldErrors,
    conflictingKeys,
    hasUnsavedEditorChanges,
    changedIniFields,
    changedMetadataFields,
    updateModInfo,
    savePreviewImage,
    removePreviewImage,
    clearPreviewImages,
    restorePreviewImage,
    writeModIni,
    previewImagesQuery,
    showUnsavedModal,
    applyPendingTransition,
    saveMetadata,
    discardMetadata,
    saveEditor,
    discardEditor,
    requestToggleSection,
    updateEditorField,
  } = usePreviewPanelState();
  const actions = useSharedModActions({
    switchSurface: 'preview',
  });
  const canEdit = Boolean(activePath) && !sourceUnavailableMessage && !folderNameConflict;
  const interactiveActivePath = folderNameConflict ? null : activePath;
  const canOpenStudio3d = Boolean(
    activeGame?.id &&
    interactiveActivePath &&
    !safeModeActive &&
    selectedFolder?.node_kind === 'terminal_mod',
  );
  const [studioToggleVars, setStudioToggleVars] = useState<Record<string, number> | undefined>(
    undefined,
  );
  useEffect(() => {
    setStudioToggleVars(undefined);
  }, [interactiveActivePath, isStudioOpen]);
  const studioScene = useMod3dScene({
    gameId: activeGame?.id ?? null,
    folderPath: interactiveActivePath,
    title: resolvedTitle || selectedFolder?.name || '',
    thumbnailPath: selectedFolder?.thumbnail_path ?? null,
    profileId: resolveGameShaderProfileId(activeGame?.game_type),
    presetId: lightingConfig.preset,
    toggleVars: studioToggleVars,
    enabled: isStudioOpen && canOpenStudio3d,
  });

  useEffect(() => {
    setIsStudioOpen(false);
  }, [activePath, safeModeActive]);
  const debouncedActivePath = useDebouncedSelection(interactiveActivePath, 120);
  const modHealthPath =
    sourceUnavailableMessage || !selectedFolder?.is_effectively_active ? null : debouncedActivePath;
  const modHealth = useModHealth(modHealthPath);
  const modHealthReport = modHealth.data ? toModHealthPanelData(modHealth.data) : null;

  const boundedImageIndex = Math.min(currentImageIndex, Math.max(images.length - 1, 0));
  const currentImagePath = images[boundedImageIndex] ?? null;
  const warningSummary = previewSummary?.warning_summary ?? null;
  const primaryWarningText = warningSummary?.messages[0]
    ? formatWorkspaceWarning(t, warningSummary.messages[0])
    : null;
  const warningTooltip =
    warningSummary?.messages
      .map((entry) => formatWorkspaceWarning(t, entry) ?? '')
      .filter(Boolean)
      .join('\n') || null;

  const {
    importInputRef,
    confirmRemoveOpen,
    confirmClearOpen,
    setConfirmRemoveOpen,
    setConfirmClearOpen,
    pasteThumbnailFromClipboard,
    importImageFromUrl,
    handleDropFiles,
    isImportingUrl = false,
    triggerThumbnailImport,
    handleImportInputChange,
    requestRemoveCurrentImage,
    confirmRemoveCurrentImage,
    requestClearAllImages,
    confirmClearAllImages,
    restoreCurrentImage,
    setCurrentAsPrimaryThumbnail,
    isPromotingThumbnail = false,
    requestImportArchives,
    requestImportFolders,
  } = usePreviewActions({
    activeGameId: activeGame?.id ?? null,
    activePath: interactiveActivePath,
    selectedFolder,
    images,
    currentImagePath,
    setCurrentImageIndex,
    savePreviewImage,
    removePreviewImage,
    clearPreviewImages,
    restorePreviewImage,
  });
  usePreviewEffects({
    activePath: interactiveActivePath,
    canEdit,
    isBusy: savePreviewImage.isPending || isPromotingThumbnail,
    pasteThumbnailFromClipboard,
  });

  const { availableUpdateCount, crossModConflicts } = usePreviewPanelQueries({
    activeGameId: activeGame?.id ?? null,
    interactiveActivePath,
    selectedFolderName: selectedFolder?.name,
    selectedFolderOwnerObjectId: selectedFolder?.owner_object_id,
    hasKeyBindSections: keyBindSections.length > 0,
    safeModeActive,
  });

  const discoveredLinkQuery = useQuery({
    queryKey: ['discover-mod-link', activeGame?.id ?? null, null, debouncedActivePath],
    queryFn: () =>
      typeof commands.discoverGetModLink === 'function'
        ? commands.discoverGetModLink(activeGame!.id, null, debouncedActivePath!)
        : Promise.resolve(null),
    enabled: Boolean(
      activeGame?.id && debouncedActivePath && typeof commands.discoverGetModLink === 'function',
    ),
    staleTime: 60_000,
  });
  const hasKnownUpdateSource = Boolean(discoveredLinkQuery.data || availableUpdateCount > 0);

  const {
    preferencesEnabled,
    preferencesQuery,
    invalidatePrefs,
    isSaving: isSavingPreferences,
    savePreferencesMutation,
    resetPreferencesMutation,
    purgeOrphansMutation,
    enablePersistMutation,
    saveAsIniDefaultMutation,
    restoreOrigBackupMutation,
  } = useModPreferences(activeGame?.id, interactiveActivePath, canEdit);

  const backdropVariantUrl = usePreviewVariantUrl(
    activeGame?.id ?? null,
    interactiveActivePath,
    currentImagePath || images[0] || null,
    'backdrop',
    Boolean(interactiveActivePath && (currentImagePath || images[0])),
  );

  useLayoutEffect(() => {
    const panel = panelRef.current;
    const header = headerRef.current;
    if (!panel || !header) return;

    const syncHeaderHeight = () => {
      panel.style.setProperty('--preview-header-height', `${header.offsetHeight}px`);
    };

    syncHeaderHeight();
    const observer = new ResizeObserver(syncHeaderHeight);
    observer.observe(header);
    return () => observer.disconnect();
  }, [activePath]);

  if (isPreviewLoading) {
    return <PreviewLoadingState />;
  }

  if (previewError) {
    return (
      <PreviewErrorState
        errorMessage={formatAppError(previewError)}
        onRetry={() => {
          void retryPreview();
        }}
      />
    );
  }

  if (!activePath) {
    return (
      <PreviewEmptyState
        sourceUnavailableMessage={sourceUnavailableMessage}
        onImportArchives={() => {
          void requestImportArchives();
        }}
        onImportFolders={() => {
          void requestImportFolders();
        }}
      />
    );
  }

  if (folderNameConflict) {
    return (
      <PreviewFolderConflictState
        conflict={folderNameConflict}
        onBack={() => runtime.clearSelection({ resetExplorer: true, clearObjectSelection: true })}
        onResolve={() => openFolderConflictManagerDialog(folderNameConflict.group_id)}
      />
    );
  }

  return (
    <div
      ref={panelRef}
      key={activePath}
      className="preview-panel workspace-context-enter workspace-scroll-owner relative isolate flex h-full w-full max-w-none flex-col overflow-y-auto border-l border-base-content/5 bg-base-100/85 px-4 pb-5 pt-[var(--workspace-topbar-height)]"
    >
      {backdropVariantUrl && (
        <img
          src={backdropVariantUrl}
          alt=""
          aria-hidden="true"
          className="pointer-events-none absolute inset-0 -z-10 h-full w-full object-cover opacity-[0.07]"
        />
      )}
      <input
        ref={importInputRef}
        type="file"
        accept="image/png,image/jpeg,image/webp,image/gif"
        className="hidden"
        onChange={(event) => {
          void handleImportInputChange(event);
        }}
      />

      <PreviewConfirmDialogs
        confirmRemoveOpen={confirmRemoveOpen}
        confirmClearOpen={confirmClearOpen}
        showUnsavedModal={showUnsavedModal}
        isSaving={writeModIni.isPending || updateModInfo.isPending}
        hasValidationErrors={Object.keys(fieldErrors).length > 0}
        modName={titleDraft || selectedFolder?.name}
        categoryName={selectedFolder?.category ?? undefined}
        changedIniFields={changedIniFields}
        changedMetadataFields={changedMetadataFields}
        onCancelRemove={() => setConfirmRemoveOpen(false)}
        onConfirmRemove={() => {
          void confirmRemoveCurrentImage();
        }}
        onCancelClear={() => setConfirmClearOpen(false)}
        onConfirmClear={() => {
          void confirmClearAllImages();
        }}
        onCancelUnsaved={() => {
          dispatchWorkspaceRuntimeEvent({ type: 'PREVIEW_TRANSITION_CANCELLED' });
        }}
        onDiscardUnsaved={() => {
          discardMetadata();
          discardEditor();
          applyPendingTransition();
        }}
        onSaveUnsaved={async () => {
          const metadataSaved = await saveMetadata();
          if (!metadataSaved) {
            return;
          }
          const editorSaved = await saveEditor();
          if (!editorSaved) {
            return;
          }
          applyPendingTransition();
        }}
      />

      <div ref={headerRef}>
        <PreviewHeader
          selectedFolder={selectedFolder}
          resolvedTitle={resolvedTitle}
          resolvedSubtitle={resolvedSubtitle}
          titleDraft={titleDraft}
          warningText={primaryWarningText}
          warningTooltip={warningTooltip}
          sourceUnavailableMessage={sourceUnavailableMessage}
          hasKnownUpdateSource={hasKnownUpdateSource}
          hasAvailableUpdate={availableUpdateCount > 0}
          isCheckingUpdate={checkModUpdatesMutation.isPending}
          onCheckUpdate={() => {
            if (!checkModUpdatesMutation.isPending) {
              checkModUpdatesMutation.mutate({});
            }
          }}
          canEdit={canEdit}
          actions={actions}
          onTitleChange={setTitleDraft}
          onBackToGrid={() => setMobilePane('grid')}
          onClearSelection={() =>
            runtime.clearSelection({ resetExplorer: true, clearObjectSelection: true })
          }
        />
      </div>

      <GallerySection
        images={images}
        showHiddenImages={showHiddenImages}
        hasHiddenImages={hiddenImagePaths.size > 0}
        currentImageHidden={Boolean(currentImagePath && hiddenImagePaths.has(currentImagePath))}
        hasVisibleImages={hasVisibleImages}
        onToggleShowHidden={() => setShowHiddenImages((show) => !show)}
        onRestoreCurrent={() => {
          void restoreCurrentImage();
        }}
        imageRefreshKey={previewImagesQuery.dataUpdatedAt}
        currentImageIndex={currentImageIndex}
        isFetching={previewImagesQuery.isFetching}
        canEdit={canEdit}
        isMutating={
          savePreviewImage.isPending ||
          removePreviewImage.isPending ||
          clearPreviewImages.isPending ||
          restorePreviewImage.isPending ||
          isPromotingThumbnail ||
          isImportingUrl
        }
        onSetAsThumbnail={() => {
          void setCurrentAsPrimaryThumbnail();
        }}
        onCropThumbnail={() => setIsCropModalOpen(true)}
        onBatchCrop={() => setIsBatchCropOpen(true)}
        captureControl={
          activeGame?.id && interactiveActivePath ? (
            <ScreenshotCaptureControl
              gameId={activeGame.id}
              modPath={interactiveActivePath}
              objectName={titleDraft || selectedFolder?.name || 'Mod'}
              disabled={!canEdit}
              onCapturedAndSaved={async (savedPath) => {
                const refetched = await previewImagesQuery.refetch();
                const updatedList = refetched.data ?? [];
                const foundIdx = updatedList.findIndex((entry) => entry.path === savedPath);
                if (foundIdx >= 0) {
                  setCurrentImageIndex(foundIdx);
                }
                void publishQueryScopes(
                  queryClient,
                  ['previewDetails', 'workspaceViewModel'],
                  'active',
                );
                setIsCropModalOpen(true);
              }}
            />
          ) : undefined
        }
        onDropFiles={(files) => {
          void handleDropFiles(files);
        }}
        onDropImageUrl={(imageUrl) => {
          void importImageFromUrl(imageUrl);
        }}
        onPrev={() => setCurrentImageIndex((prev) => (prev === 0 ? images.length - 1 : prev - 1))}
        onNext={() => setCurrentImageIndex((prev) => (prev + 1) % Math.max(images.length, 1))}
        onSelectIndex={setCurrentImageIndex}
        onPaste={() => {
          void pasteThumbnailFromClipboard();
        }}
        onImport={() => {
          triggerThumbnailImport();
        }}
        onRequestRemoveCurrent={() => {
          requestRemoveCurrentImage();
        }}
        onRequestClearAll={() => {
          requestClearAllImages();
        }}
        onOpenStudio3d={canOpenStudio3d ? () => setIsStudioOpen(true) : undefined}
      />

      {/* Prominent Mods Studio CTA directly below preview image */}
      {selectedFolder && (
        <div className="mb-3">
          <ModStudioStatusBadge
            gameId={activeGame?.id ?? null}
            gameType={activeGame?.game_type ?? null}
            folderPath={selectedFolder.path}
            folderName={selectedFolder.folder_name}
            enabled={selectedFolder.capabilities.can_open_in_explorer}
            prominent
          />
        </div>
      )}

      {/* Smart update notice bar: only shown when a newer version is available */}
      {availableUpdateCount > 0 && (
        <button
          type="button"
          className="mb-3 flex w-full items-center justify-between gap-2 rounded-lg border border-primary/35 bg-primary/10 px-3 py-2 text-left text-xs text-primary transition-colors duration-150 hover:bg-primary/15"
          onClick={() => {
            updatesSectionRef.current?.scrollIntoView({ behavior: 'smooth', block: 'start' });
          }}
        >
          <span className="flex min-w-0 items-center gap-2 font-medium">
            <Download size={14} className="shrink-0" aria-hidden="true" />
            <span className="truncate">
              {t('preview:mod_updates.new_update_available', 'New update available')}
            </span>
          </span>
          <span className="shrink-0 text-[11px] font-semibold">
            {t('preview:mod_updates.download_action', 'Download')}
          </span>
        </button>
      )}

      {/* Unified Metadata + Note/Description + Safety overlay dropdown + GameBanana link */}
      <MetadataSection
        gameId={activeGame?.id ?? null}
        modId={selectedFolder?.id ?? null}
        ownerObjectId={selectedFolder?.owner_object_id ?? null}
        targetSkin={selectedFolder?.target_skin ?? null}
        targetSkinSource={selectedFolder?.target_skin_source ?? null}
        isEditing={isMetadataEditing}
        onEditingChange={setMetadataEditing}
        activePath={activePath}
        authorDraft={authorDraft}
        descriptionDraft={descriptionDraft}
        metadataDirty={metadataDirty}
        canEdit={canEdit}
        onAuthorChange={setAuthorDraft}
        onDescriptionChange={setDescriptionDraft}
        onDiscard={discardMetadata}
      />

      {/* Mod Health directly below Metadata (perf tier first + Optimize + Assets/Issues cards) */}
      <div ref={healthSectionRef}>
        <ModHealthSection
          report={modHealthReport}
          isLoading={modHealth.isFetching}
          errorMessage={modHealth.isError ? formatAppError(modHealth.error) : null}
          gameId={activeGame?.id ?? null}
          folderPath={interactiveActivePath}
          modsRoot={activeGame?.mod_path ?? null}
          onRecheck={() => {
            void modHealth.refetch();
          }}
          onOpenIssueFile={(filePath) => {
            if (!activeGame?.id || !interactiveActivePath) return;
            void commands
              .openIniInEditor(activeGame.id, interactiveActivePath, filePath)
              .catch((error) => {
                toast.error(
                  t('preview:errors.open_location_failed', { error: formatAppError(error) }),
                );
              });
          }}
        />
      </div>

      {/* Keybinds: auto-hidden if mod has no keybind sections or raw INI fallbacks */}
      {(keyBindSections.length > 0 || rawFallbackFiles.length > 0) && (
        <IniEditorSection
          activePath={activePath}
          activeGameId={activeGame?.id ?? null}
          activeObjectName={selectedFolder?.name}
          selectedFolderName={selectedFolder?.folder_name}
          sections={keyBindSections}
          rawFallbackFiles={rawFallbackFiles}
          openSectionIds={openSectionIds}
          draftByField={draftByField}
          fieldErrors={fieldErrors}
          conflictingKeys={conflictingKeys}
          crossModConflicts={crossModConflicts}
          editorDirty={hasUnsavedEditorChanges}
          isSaving={writeModIni.isPending}
          canEdit={canEdit}
          onToggleSection={requestToggleSection}
          onFieldChange={updateEditorField}
          onSave={async () => saveEditor()}
          onDiscard={discardEditor}
          onBackupRestored={() => {
            discardEditor();
            invalidatePrefs();
            void publishQueryScopes(queryClient, ['previewDetails'], 'active');
          }}
        />
      )}

      {/* Saved Looks / Preferences: only shown when available */}
      {preferencesEnabled && (
        <ModPreferencesSection
          gameId={activeGame?.id}
          folderPath={activePath}
          modName={selectedFolder?.name ?? null}
          preferences={preferencesQuery.data}
          isLoading={preferencesQuery.isLoading && !preferencesQuery.data}
          isSaving={isSavingPreferences}
          onSave={async (entries) => {
            await savePreferencesMutation.mutateAsync(entries);
          }}
          onSaveAsDefault={async (entries) => {
            await saveAsIniDefaultMutation.mutateAsync(entries);
          }}
          onEnablePersist={async () => {
            await enablePersistMutation.mutateAsync();
          }}
          onRestoreOriginal={async () => {
            await restoreOrigBackupMutation.mutateAsync();
          }}
          onResetDefaults={async () => {
            await resetPreferencesMutation.mutateAsync();
          }}
          onPurgeOrphans={async () => {
            await purgeOrphansMutation.mutateAsync();
          }}
        />
      )}

      {/* Tools & smart Updates (hidden when idle) */}
      <div className="space-y-3">
        {activeGame?.id && interactiveActivePath && (
          <ModToolingSection gameId={activeGame.id} folderPath={interactiveActivePath} />
        )}

        <div ref={updatesSectionRef}>
          <ModUpdatesSection
            gameId={activeGame?.id ?? null}
            folderPath={interactiveActivePath}
            safeModeActive={safeModeActive}
            hideWhenIdle
          />
        </div>
      </div>

      <PreviewCropModals
        queryClient={queryClient}
        interactiveActivePath={interactiveActivePath}
        images={images}
        dataUpdatedAt={previewImagesQuery.dataUpdatedAt}
        modName={titleDraft || selectedFolder?.name || 'Mod'}
        initialCrop={selectedFolder?.thumbnail_crop ?? null}
        isBatchCropOpen={isBatchCropOpen}
        isCropModalOpen={isCropModalOpen}
        isSavingModInfo={updateModInfo.isPending}
        onCloseBatchCrop={() => setIsBatchCropOpen(false)}
        onCloseCropModal={() => setIsCropModalOpen(false)}
        removePreviewImage={removePreviewImage.mutateAsync}
        updateModInfo={updateModInfo.mutateAsync}
        refetchPreviewImages={previewImagesQuery.refetch}
      />

      <PreviewPanelModals
        deleteConfirm={actions.deleteConfirm}
        setDeleteConfirm={actions.setDeleteConfirm}
        handleDeleteConfirm={actions.handleDeleteConfirm}
        duplicateWarning={actions.duplicateWarning}
        handleDuplicateForceEnable={actions.handleDuplicateForceEnable}
        handleDuplicateEnableOnly={actions.handleDuplicateEnableOnly}
        handleDuplicateCancel={actions.handleDuplicateCancel}
      />

      {isStudioOpen && canOpenStudio3d && activeGame?.id && (
        <Suspense fallback={null}>
          <LightingStudioModal
            open
            gameId={activeGame.id}
            folderPath={interactiveActivePath}
            payload={studioScene.payload}
            isLoading={studioScene.isLoading}
            warnings={studioScene.warnings}
            initialConfig={lightingConfig}
            onConfigChange={setLightingConfig}
            onToggleVarsChange={setStudioToggleVars}
            onFaceImported={studioScene.reload}
            onClose={() => setIsStudioOpen(false)}
          />
        </Suspense>
      )}
    </div>
  );
}
