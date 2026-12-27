import { useCallback, useEffect, useLayoutEffect, useMemo, useRef } from 'react';
import { createPortal } from 'react-dom';
import { CheckCircle2, Loader2 } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { BodyShapeParams, StudioVariantEntry } from '@/shared/api/tauri/bindings.gen';
import {
  loadPersistedLightingConfig,
  type Mod3dPickedMesh,
  type WebGpuViewportHandle,
} from '@/features/mod-3d-viewer/@x/mod-studio';
import { ModMergerModal } from '@/features/mod-merger/@x/mod-studio';
import { isEditableTarget } from '@/shared/lib/isEditableTarget';
import { toast } from '@/shared/ui/toast';
import type { StudioRecipePreset } from './components/presetStorage';
import { isPresetLevel, LEVEL_DEFAULTS, type StudioTab } from './components/studioConstants';
import { StudioFooter } from './components/StudioFooter';
import { StudioHeader } from './components/StudioHeader';
import { StudioInspectorAccordion } from './components/StudioInspectorAccordion';
import { StudioViewportStage } from './components/StudioViewportStage';
import { VariantsSidebar } from './components/VariantsSidebar';
import { ViewportMediaStrip } from './components/ViewportMediaStrip';
import { useBodyShapeController, type BodyShapePresetDef } from './hooks/useBodyShapeController';
import {
  useMaterialStudioController,
  type StudioSnapshot,
} from './hooks/useMaterialStudioController';
import { useModDoctorController } from './hooks/useModDoctorController';
import { usePartsKeysController } from './hooks/usePartsKeysController';
import { useStudioHistory } from './hooks/useStudioHistory';
import { useStudioSessionStore } from './studioSessionStore';
import { useVariantsController } from './hooks/useVariantsController';
import {
  findEntryForPickedHit,
  formatStudioSummary,
  getActiveRecolorLayers,
  matchActiveRecipeId,
} from './lib/studioDomain';

interface ModStudioModalProps {
  open: boolean;
  gameId: string;
  folderPath: string;
  folderName: string;
  onClose: () => void;
  onMutated?: () => void;
}

interface UnifiedStudioSnapshot {
  studio: StudioSnapshot;
  body: BodyShapeParams;
}

export function ModStudioModal({
  open,
  gameId,
  folderPath,
  folderName,
  onClose,
  onMutated,
}: ModStudioModalProps) {
  const { t } = useTranslation('common');
  const {
    inspectMode,
    compareOriginal,
    lightingPreset,
    activeViewport,
    splitPct,
    confirmDiscardOpen,
    mergerOpen,
    variantDirty,
    pickedInspectHit,
    setInspectMode,
    setCompareOriginal,
    setLightingPreset,
    setActiveViewport,
    setSplitPct,
    setConfirmDiscardOpen,
    setMergerOpen,
    setVariantDirty,
    setPickedInspectHit,
    resetSession,
  } = useStudioSessionStore();
  const viewportHandleRef = useRef<WebGpuViewportHandle | null>(null);

  const studio = useMaterialStudioController({
    open,
    gameId,
    folderPath,
    onMutated,
    t,
  });
  const bodyShape = useBodyShapeController({
    open,
    active: studio.activeTab === 'body_shape' || studio.activeTab === 'fix_tools',
    show3dPreview: studio.show3dPreview,
    gameId,
    folderPath,
    onMutated,
    t,
  });
  const partsKeys = usePartsKeysController({
    open,
    active: studio.activeTab === 'parts_keys' || studio.activeTab === 'fix_tools',
    gameId,
    folderPath,
    onMutated,
    t,
  });
  const modDoctor = useModDoctorController({
    open,
    active: studio.activeTab === 'fix_tools',
    gameId,
    folderPath,
    onMutated,
    t,
  });
  const variants = useVariantsController({
    open,
    gameId,
    folderPath,
    onMutated,
    t,
  });

  const {
    getSnapshot: studioGetSnapshot,
    applySnapshot: studioApplySnapshot,
    applyGlossyParams: studioApplyGlossyParams,
    handleApplyRecipe: studioHandleApplyRecipe,
    handleSaveRecipe: studioHandleSaveRecipe,
    handleSelectPreviewPath: studioHandleSelectPreviewPath,
    handlePickUv: studioHandlePickUv,
    handlePickUvCoords: studioHandlePickUvCoords,
    handleChangeRecolorLayers: studioHandleChangeRecolorLayers,
    buildParams: studioBuildParams,
    emitMutated: studioEmitMutated,
    setSelectedPaths: studioSetSelectedPaths,
    setShowCompare: studioSetShowCompare,
    setShow3dPreview: studioSetShow3dPreview,
    setActiveTab: studioSetActiveTab,
    setActiveUvLayerIdx: studioSetActiveUvLayerIdx,
  } = studio;
  const {
    getParams: bodyGetParams,
    setParams: bodySetParams,
    setSelectedPaths: bodySetSelectedPaths,
    applyPreset: bodyApplyPreset,
    resetSliders: bodyResetSliders,
    ensureLoaded: bodyEnsureLoaded,
  } = bodyShape;
  const {
    setActiveVariantId: variantsSetActiveVariantId,
    upsert: variantsUpsert,
    remove: variantsRemove,
    saveHotkeys: variantsSaveHotkeys,
  } = variants;
  const { reloadPrefs: partsReloadPrefs } = partsKeys;

  const captureUnifiedSnapshot = useCallback(
    (): UnifiedStudioSnapshot => ({
      studio: studioGetSnapshot(),
      body: bodyGetParams(),
    }),
    [bodyGetParams, studioGetSnapshot],
  );

  const applyUnifiedSnapshot = useCallback(
    (snap: UnifiedStudioSnapshot) => {
      setCompareOriginal(false);
      studioApplySnapshot(snap.studio);
      bodySetParams(snap.body);
      const hasBodyFx =
        (snap.body.chest ?? 0) !== 0 ||
        (snap.body.waist_belly ?? 0) !== 0 ||
        (snap.body.hips ?? 0) !== 0 ||
        (snap.body.thighs ?? 0) !== 0 ||
        (snap.body.chest_jiggle ?? 0) > 0;
      if (hasBodyFx) {
        bodyEnsureLoaded();
      }
    },
    [bodyEnsureLoaded, bodySetParams, setCompareOriginal, studioApplySnapshot],
  );

  const history = useStudioHistory<UnifiedStudioSnapshot>(
    captureUnifiedSnapshot,
    applyUnifiedSnapshot,
    t,
  );
  const {
    pushUndo: historyPushUndo,
    recordBurst: historyRecordBurst,
    handleUndo: historyHandleUndo,
    handleRedo: historyHandleRedo,
    markClean: historyMarkClean,
    clearHistory: historyClearHistory,
    resetAll: historyResetAll,
  } = history;

  useEffect(() => {
    resetSession();
    historyResetAll();
  }, [open, gameId, folderPath, resetSession, historyResetAll]);

  const markCleanState = useCallback(() => {
    setVariantDirty(false);
    historyMarkClean();
  }, [historyMarkClean, setVariantDirty]);

  const markDirtyState = useCallback(() => {
    setCompareOriginal(false);
    setVariantDirty(true);
  }, [setCompareOriginal, setVariantDirty]);

  const handleBodyParamsChange = useCallback(
    (updater: (prev: BodyShapeParams) => BodyShapeParams) => {
      setCompareOriginal(false);
      historyRecordBurst('bodyParams');
      setVariantDirty(true);
      bodySetParams(updater);
    },
    [bodySetParams, historyRecordBurst, setCompareOriginal, setVariantDirty],
  );

  const handleBodyPreset = useCallback(
    (preset: BodyShapePresetDef) => {
      setCompareOriginal(false);
      historyPushUndo();
      setVariantDirty(true);
      bodyApplyPreset(preset);
    },
    [bodyApplyPreset, historyPushUndo, setCompareOriginal, setVariantDirty],
  );

  const handleBodyReset = useCallback(() => {
    setCompareOriginal(false);
    historyPushUndo();
    setVariantDirty(true);
    bodyResetSliders();
  }, [bodyResetSliders, historyPushUndo, setCompareOriginal, setVariantDirty]);

  const handleUnifiedUndo = useCallback(() => {
    const res = historyHandleUndo();
    if (res.applied) {
      setCompareOriginal(false);
      setVariantDirty(!res.isClean);
    }
  }, [historyHandleUndo, setCompareOriginal, setVariantDirty]);

  const handleUnifiedRedo = useCallback(() => {
    const res = historyHandleRedo();
    if (res.applied) {
      setCompareOriginal(false);
      setVariantDirty(!res.isClean);
    }
  }, [historyHandleRedo, setCompareOriginal, setVariantDirty]);

  const unsavedCount = partsKeys.dirtyCount + (variantDirty ? 1 : 0);

  const requestClose = useCallback(() => {
    if (unsavedCount > 0 && !confirmDiscardOpen) {
      setConfirmDiscardOpen(true);
      return;
    }
    setConfirmDiscardOpen(false);
    onClose();
  }, [confirmDiscardOpen, onClose, unsavedCount]);

  // Ref-backed keyboard handler so slider ticks never re-register window listeners.
  const keydownRef = useRef({
    activeViewport,
    show3dPreview: studio.show3dPreview,
    handleUnifiedUndo,
    handleUnifiedRedo,
    requestClose,
  });
  useLayoutEffect(() => {
    keydownRef.current = {
      activeViewport,
      show3dPreview: studio.show3dPreview,
      handleUnifiedUndo,
      handleUnifiedRedo,
      requestClose,
    };
  }, [activeViewport, handleUnifiedRedo, handleUnifiedUndo, requestClose, studio.show3dPreview]);

  useEffect(() => {
    if (!open) return;
    const onKeyDown = (event: KeyboardEvent) => {
      const state = keydownRef.current;
      const isEditable = isEditableTarget(event.target);
      const isInteractive = Boolean(
        event.target instanceof Element &&
        event.target.closest(
          'button, a, input, select, textarea, [contenteditable="true"], [role="button"], [role="slider"], [role="switch"], [role="tab"], [role="menuitem"], [role="option"], [role="checkbox"], [role="radio"], [role="combobox"], [role="listbox"]',
        ),
      );
      if (event.key === 'Escape') {
        event.preventDefault();
        state.requestClose();
        return;
      }
      if (isEditable) return;
      const key = event.key.toLowerCase();
      if ((event.ctrlKey || event.metaKey) && key === 'z') {
        event.preventDefault();
        if (event.shiftKey) state.handleUnifiedRedo();
        else state.handleUnifiedUndo();
        return;
      }
      if (!event.ctrlKey && !event.metaKey && !event.altKey) {
        if (key === 'r' && state.show3dPreview && state.activeViewport === '3d') {
          event.preventDefault();
          viewportHandleRef.current?.resetView();
        } else if (
          key === ' ' &&
          !isInteractive &&
          state.show3dPreview &&
          state.activeViewport === '3d'
        ) {
          event.preventDefault();
          setCompareOriginal((prev) => !prev);
        }
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [open]);

  const live3dConfig = useMemo(() => {
    const base = loadPersistedLightingConfig();
    return {
      ...base,
      preset: lightingPreset,
      keyLightIntensity: lightingPreset === 'night' ? 0.85 : 1.05,
      keyLightAzimuthDeg: -26,
      keyLightElevationDeg: lightingPreset === 'sunset' ? 18 : 34,
      toonShadows: true,
      doubleSided: true,
      glossyMaterials: true,
    };
  }, [lightingPreset]);

  const previewToggleVars = useMemo(() => {
    const entries = Object.entries(partsKeys.drafts);
    if (entries.length === 0) return null;
    const out: Record<string, number> = {};
    for (const [rawKey, rawVal] of entries) {
      const num = Number(rawVal);
      if (!Number.isFinite(num)) continue;
      const trimmed = rawKey.trim().toLowerCase();
      if (!trimmed) continue;
      const key = trimmed.startsWith('$') ? trimmed : `$${trimmed}`;
      out[key] = num;
    }
    return Object.keys(out).length > 0 ? out : null;
  }, [partsKeys.drafts]);

  const handleRestoreAll = useCallback(() => {
    void (async () => {
      let anyReverted = 0;
      if (studio.plan?.has_any_backup) {
        if (await studio.handleRevert({ silent: true, suppressNotify: true })) {
          anyReverted += 1;
        }
      }
      if (bodyShape.plan?.has_any_backup) {
        if (await bodyShape.handleRevert({ suppressNotify: true })) {
          anyReverted += 1;
        }
      }
      if (partsKeys.prefs?.has_orig_backup) {
        await partsKeys.handleRestoreOrig();
        anyReverted += 1;
      }
      if ((modDoctor.texBackup?.file_count ?? 0) > 0) {
        await modDoctor.handleRestoreTextures();
        anyReverted += 1;
      }
      if (anyReverted > 0) {
        studio.emitMutated();
        markCleanState();
        studio.setAppliedSuccess({ count: anyReverted, isRevert: true });
      }
    })();
  }, [bodyShape, markCleanState, modDoctor, partsKeys, studio]);

  const handleInspectPickUv = useCallback(
    (hit: Mod3dPickedMesh, excludeMode: boolean) => {
      if (!hit.uv) return;
      const targetMatch = findEntryForPickedHit(studio.plan?.entries ?? [], hit);
      if (!targetMatch) return;
      historyPushUndo();
      studioSetActiveTab('recolor');
      setVariantDirty(true);
      const seed = { u: hit.uv.u, v: hit.uv.v, tolerance: studio.uvTolerance };
      const existingLayers = getActiveRecolorLayers(studio.recolorLayers, studio.recolor);
      const nextUvIdx = existingLayers.filter((l) => l.target === 'custom_uv').length;
      const nextLayer = {
        target: 'custom_uv' as const,
        preset: 'custom' as const,
        target_hex: studio.recolor.target_hex || '#3b82f6',
        strength: excludeMode ? 100 : studio.recolor.strength || 85,
        custom_uv_seed: seed,
        preserve_metallic: true,
        exclude_mode: excludeMode,
      };
      studioSetActiveUvLayerIdx(nextUvIdx);
      studioHandleChangeRecolorLayers([...existingLayers, nextLayer]);
      void studioHandlePickUvCoords(targetMatch.rel_path, hit.uv.u, hit.uv.v, nextUvIdx);
      setPickedInspectHit(null);
    },
    [
      historyPushUndo,
      studio.plan?.entries,
      studio.recolor,
      studio.recolorLayers,
      studio.uvTolerance,
      studioHandleChangeRecolorLayers,
      studioHandlePickUvCoords,
      studioSetActiveTab,
      studioSetActiveUvLayerIdx,
    ],
  );

  const handleInspectOpenTexture = useCallback(
    (hit: Mod3dPickedMesh) => {
      const targetMatch = findEntryForPickedHit(studio.plan?.entries ?? [], hit);
      if (!targetMatch) return;
      studioHandleSelectPreviewPath(targetMatch.rel_path);
      setActiveViewport(targetMatch.rel_path);
      setPickedInspectHit(null);
    },
    [studio.plan?.entries, studioHandleSelectPreviewPath],
  );

  const handlePickMesh = useCallback(
    (hit: Mod3dPickedMesh) => {
      setPickedInspectHit(hit);
      const entries = studio.plan?.entries ?? [];
      const hint = [hit.label, hit.id, hit.diffuseRelPath ?? '', hit.lightMapRelPath ?? '']
        .join(' ')
        .toLowerCase();
      // Point-and-pick UV directly in 3D when Recolor accordion is open.
      if (studio.activeTab === 'recolor' && hit.uv) {
        const targetMatch = findEntryForPickedHit(entries, hit);
        if (targetMatch) {
          historyPushUndo();
          setVariantDirty(true);
          void studioHandlePickUvCoords(targetMatch.rel_path, hit.uv.u, hit.uv.v);
          toast.info(t('glossy_skin.inspect_selected', { part: hit.label || hit.id }));
          return;
        }
      }
      if (hint.includes('face')) {
        const match = findEntryForPickedHit(entries, hit, true);
        if (match) studioHandleSelectPreviewPath(match.rel_path);
        studioSetActiveTab('skin');
      } else if (hint.includes('head') || hint.includes('hair')) {
        historyPushUndo();
        setVariantDirty(true);
        studioSetActiveTab('recolor');
        const base = getActiveRecolorLayers(studio.recolorLayers, studio.recolor);
        studioHandleChangeRecolorLayers([
          ...base.filter((l) => l.target !== 'hair'),
          { target: 'hair', preset: 'blue', target_hex: '#3b82f6', strength: 85 },
        ]);
      } else if (hit.lightMapRelPath) {
        const match = findEntryForPickedHit(entries, {
          lightMapRelPath: hit.lightMapRelPath,
          diffuseRelPath: null,
        });
        if (match) studioHandleSelectPreviewPath(match.rel_path);
        studioSetActiveTab('wet_cloth');
      }
      toast.info(t('glossy_skin.inspect_selected', { part: hit.label || hit.id }));
    },
    [
      historyPushUndo,
      studio.activeTab,
      studio.plan?.entries,
      studio.recolor,
      studio.recolorLayers,
      studioHandleChangeRecolorLayers,
      studioHandlePickUvCoords,
      studioHandleSelectPreviewPath,
      studioSetActiveTab,
      t,
    ],
  );

  const handleApplyRecipeWithBody = useCallback(
    (recipe: StudioRecipePreset) => {
      historyPushUndo();
      studioHandleApplyRecipe(recipe);
      setVariantDirty(true);
      if (recipe.bodyShape) {
        bodySetParams((prev) => ({
          ...prev,
          chest: recipe.bodyShape!.chest,
          waist_belly: recipe.bodyShape!.waist_belly,
          hips: recipe.bodyShape!.hips,
          thighs: recipe.bodyShape!.thighs,
          anti_clip_conform: recipe.bodyShape!.anti_clip_conform ?? prev.anti_clip_conform,
          recompute_normals: recipe.bodyShape!.recompute_normals ?? prev.recompute_normals,
          chest_multiplier: recipe.bodyShape!.chest_multiplier ?? prev.chest_multiplier ?? 1,
          chest_jiggle: recipe.bodyShape!.chest_jiggle ?? prev.chest_jiggle ?? 0,
        }));
        void bodyEnsureLoaded();
      }
    },
    [bodyEnsureLoaded, bodySetParams, historyPushUndo, studioHandleApplyRecipe],
  );

  const handleSaveRecipeWithBody = useCallback(
    (name: string) => {
      studioHandleSaveRecipe(
        name,
        bodyShape.isNeutral
          ? null
          : {
              chest: bodyShape.params.chest ?? 0,
              waist_belly: bodyShape.params.waist_belly ?? 0,
              hips: bodyShape.params.hips ?? 0,
              thighs: bodyShape.params.thighs ?? 0,
              anti_clip_conform: bodyShape.params.anti_clip_conform,
              recompute_normals: bodyShape.params.recompute_normals,
              chest_multiplier: bodyShape.params.chest_multiplier ?? 1,
              chest_jiggle: bodyShape.params.chest_jiggle ?? 0,
            },
      );
    },
    [bodyShape.isNeutral, bodyShape.params, studioHandleSaveRecipe],
  );

  const handleSelectVariant = useCallback(
    (variant: StudioVariantEntry) => {
      variantsSetActiveVariantId(variant.id);
      setCompareOriginal(false);
      setVariantDirty(false);
      historyClearHistory();
      studioApplyGlossyParams(variant.glossy_params);
      if (variant.target_paths && variant.target_paths.length > 0) {
        studioSetSelectedPaths(new Set(variant.target_paths));
      }
      if (variant.body_paths && variant.body_paths.length > 0) {
        bodySetSelectedPaths(new Set(variant.body_paths));
      }
      if (variant.body_params) {
        bodySetParams(variant.body_params);
        void bodyEnsureLoaded(variant.body_paths);
      } else {
        bodyResetSliders();
      }
    },
    [
      bodyEnsureLoaded,
      bodyResetSliders,
      bodySetParams,
      bodySetSelectedPaths,
      historyClearHistory,
      studioApplyGlossyParams,
      studioSetSelectedPaths,
      variantsSetActiveVariantId,
    ],
  );

  const handleSaveCurrentVariant = useCallback(
    async (id: string | null, name: string) => {
      if (studio.selectedPaths.size === 0 && bodyShape.isNeutral) {
        toast.info(t('glossy_skin.variant_empty_error'));
        return;
      }
      let bodyPaths: string[] = [];
      if (!bodyShape.isNeutral) {
        bodyPaths = Array.from(bodyShape.selectedPaths);
        if (bodyPaths.length === 0) {
          const loadedPlan = await bodyEnsureLoaded();
          if (loadedPlan) {
            const recommended = loadedPlan.entries
              .filter((e) => e.recommended)
              .map((e) => e.rel_path);
            bodyPaths =
              recommended.length > 0 ? recommended : loadedPlan.entries.map((e) => e.rel_path);
          }
        }
      }
      const saved = await variantsUpsert({
        id,
        name,
        glossy_params: studioBuildParams(),
        body_params: bodyShape.isNeutral ? null : bodyShape.params,
        target_paths: Array.from(studio.selectedPaths),
        body_paths: bodyPaths,
      });
      if (saved) {
        markCleanState();
      }
    },
    [
      bodyEnsureLoaded,
      bodyShape.isNeutral,
      bodyShape.params,
      bodyShape.selectedPaths,
      markCleanState,
      studio.selectedPaths,
      studioBuildParams,
      t,
      variantsUpsert,
    ],
  );

  const handleViewportHandle = useCallback((handle: WebGpuViewportHandle | null) => {
    viewportHandleRef.current = handle;
  }, []);

  const handleToggleInspectMode = useCallback(() => {
    setInspectMode((prev) => {
      if (prev) setPickedInspectHit(null);
      return !prev;
    });
  }, []);

  const handleToggleCompareOriginal = useCallback(() => {
    setCompareOriginal((prev) => !prev);
  }, []);

  const handleDismissInspectHit = useCallback(() => {
    setPickedInspectHit(null);
  }, []);

  const handleInspectSelectUv = useCallback(
    (hit: Mod3dPickedMesh) => handleInspectPickUv(hit, false),
    [handleInspectPickUv],
  );

  const handleInspectExcludeUv = useCallback(
    (hit: Mod3dPickedMesh) => handleInspectPickUv(hit, true),
    [handleInspectPickUv],
  );

  const handleToggleShowCompare = useCallback(() => {
    studioSetShowCompare((prev) => !prev);
  }, [studioSetShowCompare]);

  const handlePickUvEvent = useCallback(
    (e: React.MouseEvent<HTMLImageElement>) => {
      void studioHandlePickUv(e);
    },
    [studioHandlePickUv],
  );

  const handleSelectViewport = useCallback(
    (target: '3d' | string) => {
      setActiveViewport(target);
      studioSetShowCompare(false);
      if (target !== '3d') studioHandleSelectPreviewPath(target);
    },
    [studioHandleSelectPreviewPath, studioSetShowCompare],
  );

  const handleSelectTab = useCallback(
    (tab: StudioTab) => {
      studioSetActiveTab(tab);
      if (tab === 'body_shape') {
        studioSetShow3dPreview(true);
        setActiveViewport('3d');
      }
    },
    [studioSetActiveTab, studioSetShow3dPreview],
  );

  const handleSelectOriginal = useCallback(() => {
    variantsSetActiveVariantId('original');
    setCompareOriginal(true);
    setVariantDirty(false);
    if (studio.show3dPreview) setActiveViewport('3d');
  }, [studio.show3dPreview, variantsSetActiveVariantId]);

  const handleSelectModVariant = useCallback(
    (folder: string) => {
      const first = studio.plan?.entries.find((e) =>
        e.rel_path.replace(/\\/g, '/').startsWith(`${folder}/`),
      );
      if (first) {
        setActiveViewport(first.rel_path);
        studioHandleSelectPreviewPath(first.rel_path);
        studioSetShowCompare(false);
      }
    },
    [studio.plan?.entries, studioHandleSelectPreviewPath, studioSetShowCompare],
  );

  const handleStartNewVariant = useCallback(
    (name: string) => {
      void handleSaveCurrentVariant(null, name);
    },
    [handleSaveCurrentVariant],
  );

  const handleRenameVariant = useCallback(
    (v: StudioVariantEntry, nextName: string) => {
      void variantsUpsert({
        id: v.id,
        name: nextName,
        glossy_params: v.glossy_params,
        body_params: v.body_params ?? null,
        target_paths: v.target_paths ?? [],
        body_paths: v.body_paths ?? [],
      });
    },
    [variantsUpsert],
  );

  const handleDeleteVariant = useCallback(
    (id: string) => {
      void (async () => {
        const wasActive = variants.activeVariantId === id;
        const nextManifest = await variantsRemove(id);
        if (!nextManifest) return;
        if (wasActive) {
          const nextVar = (nextManifest.variants ?? [])[0];
          if (nextVar) {
            handleSelectVariant(nextVar);
          } else {
            setCompareOriginal(true);
            markCleanState();
            bodyResetSliders();
          }
        }
      })();
    },
    [
      bodyResetSliders,
      handleSelectVariant,
      markCleanState,
      setCompareOriginal,
      variants.activeVariantId,
      variantsRemove,
    ],
  );

  const handleSaveHotkeys = useCallback(
    (k: string, b: string) => {
      void variantsSaveHotkeys(k, b);
    },
    [variantsSaveHotkeys],
  );

  const handleAutoVariantMutated = useCallback(() => {
    void partsReloadPrefs();
    studioEmitMutated();
  }, [partsReloadPrefs, studioEmitMutated]);

  const handleOpenMerger = useCallback(() => {
    setMergerOpen(true);
  }, []);

  const existingModVariants = useMemo(() => {
    const names = new Set<string>();
    const addFrom = (relPath: string) => {
      const clean = relPath.replace(/\\/g, '/');
      const slash = clean.indexOf('/');
      if (slash <= 0) return;
      const top = clean.slice(0, slash);
      if (top.startsWith('.') || top.toLowerCase().startsWith('disabled')) return;
      names.add(top);
    };
    for (const e of studio.plan?.entries ?? []) addFrom(e.rel_path);
    for (const e of bodyShape.plan?.entries ?? []) addFrom(e.rel_path);
    return names.size > 1 ? Array.from(names).sort((a, b) => a.localeCompare(b)) : [];
  }, [bodyShape.plan?.entries, studio.plan?.entries]);

  const activeModVariant = useMemo(() => {
    if (activeViewport === '3d') return null;
    const clean = activeViewport.replace(/\\/g, '/');
    const slash = clean.indexOf('/');
    return slash > 0 ? clean.slice(0, slash) : null;
  }, [activeViewport]);

  const activeRecipeId = useMemo(
    () =>
      matchActiveRecipeId(studio.recipes, {
        level: studio.level,
        skinTanAmount: studio.skinTanAmount,
        skinTanUndertone: studio.skinTanUndertone,
        wetPreset: studio.wetFx.preset,
        outfitFinish: studio.outfitFinish,
        stockingSheer: studio.stockingSheer,
        recolor: studio.recolor,
        recolorLayers: studio.recolorLayers,
        bodyParams: bodyShape.params,
        bodyIsNeutral: bodyShape.isNeutral,
      }),
    [
      bodyShape.isNeutral,
      bodyShape.params,
      studio.level,
      studio.outfitFinish,
      studio.recipes,
      studio.recolor,
      studio.recolorLayers,
      studio.skinTanAmount,
      studio.skinTanUndertone,
      studio.stockingSheer,
      studio.wetFx.preset,
    ],
  );

  if (!open) return null;

  const { plan } = studio;
  const activeSavedVariant =
    (variants.manifest.variants ?? []).find((v) => v.id === variants.activeVariantId) ?? null;

  const primaryLabel = activeSavedVariant
    ? t('glossy_skin.save_variant_cta')
    : studio.isRestoreNormal
      ? t('glossy_skin.restore_normal')
      : studio.level === 'none' &&
          studio.skinTanAmount === 0 &&
          studio.skinContourAmount === 0 &&
          studio.hasMaterialStudioFx
        ? t('glossy_skin.apply_material_fx', { count: studio.selectedPaths.size })
        : studio.level === 'none'
          ? studio.skinTanAmount < 0
            ? t('glossy_skin.apply_brighten', {
                pct: Math.abs(studio.skinTanAmount),
                count: studio.selectedPaths.size,
              })
            : t('glossy_skin.apply_tan', {
                pct: studio.skinTanAmount,
                count: studio.selectedPaths.size,
              })
          : studio.skinTanAmount !== 0 || studio.skinContourAmount > 0 || studio.hasMaterialStudioFx
            ? t('glossy_skin.apply_both', {
                level: isPresetLevel(studio.level)
                  ? LEVEL_DEFAULTS[studio.level].shortLabel
                  : t('glossy_skin.summary_custom'),
                count: studio.selectedPaths.size,
              })
            : t('glossy_skin.apply', {
                count: studio.selectedPaths.size,
                level: isPresetLevel(studio.level) ? LEVEL_DEFAULTS[studio.level].shortLabel : '',
              });

  const activeMaskEntry =
    plan?.entries.find((e) => e.rel_path === studio.previewPath && e.mask_preview_data_url) ?? null;
  const activeEntryHasPairedDiffuse = Boolean(
    activeMaskEntry?.target_kind === 'face_diffuse' ||
    activeMaskEntry?.target_kind === 'body_diffuse' ||
    activeMaskEntry?.paired_diffuse_rel_path,
  );
  const isBodyOnlyApply = !activeSavedVariant && studio.isRestoreNormal && !bodyShape.isNeutral;
  const isPrimaryDisabled =
    studio.busy ||
    bodyShape.busy ||
    variants.busy ||
    studio.missingCustomUvSeed ||
    (isBodyOnlyApply
      ? bodyShape.plan?.supported === false
      : !plan?.supported ||
        (activeSavedVariant
          ? studio.selectedPaths.size === 0 && bodyShape.isNeutral
          : studio.isRestoreNormal
            ? !plan.has_any_backup
            : studio.selectedPaths.size === 0));

  const formatCurrentSummary = () =>
    formatStudioSummary(
      {
        level: studio.level,
        skinTanAmount: studio.skinTanAmount,
        wetPreset: studio.wetFx.preset,
        outfitFinish: studio.outfitFinish,
        stockingSheer: studio.stockingSheer,
        recolorLayers: studio.recolorLayers,
        recolor: studio.recolor,
        hasBodyShape: !bodyShape.isNeutral,
      },
      t,
    );

  const activeMediaEntry =
    activeViewport !== '3d'
      ? (plan?.entries.find((e) => e.rel_path === activeViewport) ?? null)
      : null;
  const mediaTransformedUrl = activeMediaEntry
    ? (studio.previewLightMaps?.[activeMediaEntry.rel_path] ??
      (activeMediaEntry.paired_diffuse_rel_path
        ? studio.previewLightMaps?.[activeMediaEntry.paired_diffuse_rel_path]
        : undefined))
    : undefined;
  const canCompareMedia = Boolean(
    activeMediaEntry?.mask_preview_data_url &&
    !studio.isRestoreNormal &&
    studio.activeTab !== 'recolor',
  );
  const showingMediaCompare = studio.showCompare && canCompareMedia && Boolean(mediaTransformedUrl);
  const mediaPreviewSrc =
    studio.activeTab === 'recolor' && studio.uvPickResult?.preview_data_url
      ? studio.uvPickResult.preview_data_url
      : studio.activeTab === 'wet_cloth' && studio.clusterResult?.preview_data_url
        ? studio.clusterResult.preview_data_url
        : activeMediaEntry?.mask_preview_data_url;

  return createPortal(
    <dialog
      open
      aria-label={t('glossy_skin.title')}
      className="fixed inset-0 z-[var(--workspace-layer-modal)] m-0 flex h-screen max-h-none w-screen max-w-none flex-col overflow-hidden bg-base-100 p-0 text-base-content"
      onCancel={(event) => {
        event.preventDefault();
        requestClose();
      }}
    >
      <div
        className="flex h-full min-h-0 w-full flex-col overflow-hidden bg-base-100"
        onClick={(e) => e.stopPropagation()}
      >
        <StudioHeader
          folderName={folderName}
          plan={plan}
          hasActiveShapeStatus={bodyShape.hasActiveShapeStatus}
          busy={studio.busy || variants.busy}
          canUndo={history.canUndo}
          canRedo={history.canRedo}
          snapshotASummary={history.slotSummaries.A}
          snapshotBSummary={history.slotSummaries.B}
          activeSlot={history.activeSlot}
          compareOriginal={compareOriginal}
          show3dPreview={studio.show3dPreview}
          downloadingFace={studio.downloadingFace}
          onDownloadFace={() => void studio.handleDownloadFace()}
          onUndo={handleUnifiedUndo}
          onRedo={handleUnifiedRedo}
          onLoadSlot={(slot) => {
            if (history.handleLoadSlot(slot)) {
              setVariantDirty(true);
            }
          }}
          onSaveSlot={(slot) => {
            history.handleSaveSlot(slot, formatCurrentSummary());
          }}
          onToggleCompareOriginal={handleToggleCompareOriginal}
          onToggle3dPreview={() => {
            studio.setShow3dPreview((prev) => {
              if (!prev) {
                setActiveViewport('3d');
              } else if (activeViewport === '3d') {
                const firstEntry = plan?.entries[0]?.rel_path;
                if (firstEntry) {
                  setActiveViewport(firstEntry);
                  studio.handleSelectPreviewPath(firstEntry);
                }
              }
              return !prev;
            });
          }}
          onClose={requestClose}
        />

        {confirmDiscardOpen && (
          <div className="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b border-warning/30 bg-warning/15 px-5 py-2.5 text-xs">
            <span className="font-medium">
              {t('glossy_skin.unsaved_changes_hint', { count: unsavedCount })}
            </span>
            <div className="flex items-center gap-2">
              <button
                type="button"
                className="btn btn-ghost btn-xs"
                onClick={() => setConfirmDiscardOpen(false)}
              >
                {t('glossy_skin.keep_editing')}
              </button>
              <button
                type="button"
                className="btn btn-warning btn-xs"
                onClick={() => {
                  setConfirmDiscardOpen(false);
                  setVariantDirty(false);
                  onClose();
                }}
              >
                {t('glossy_skin.discard_changes')}
              </button>
            </div>
          </div>
        )}

        {studio.loading && !plan ? (
          <div className="flex flex-1 items-center justify-center gap-2.5 py-10 text-sm opacity-75">
            <Loader2 size={18} className="animate-spin" aria-hidden="true" />
            {t('glossy_skin.scanning')}
          </div>
        ) : studio.appliedSuccess ? (
          <div className="flex flex-1 flex-col items-center justify-center gap-4 py-10 text-center">
            <div className="flex h-20 w-20 items-center justify-center rounded-full bg-success/15 text-success">
              <CheckCircle2 size={44} aria-hidden="true" />
            </div>
            <div className="flex flex-col gap-1.5">
              <h3 className="text-lg font-semibold">
                {studio.appliedSuccess.isRevert
                  ? t('glossy_skin.success_revert_title')
                  : t('glossy_skin.success_apply_title')}
              </h3>
              <p className="text-sm opacity-70">
                {t('glossy_skin.success_hint', { count: studio.appliedSuccess.count })}
              </p>
            </div>
            <div className="mt-2 flex items-center gap-2.5">
              <button
                type="button"
                className="btn btn-ghost btn-sm"
                onClick={() => studio.setAppliedSuccess(null)}
              >
                {t('glossy_skin.edit_again')}
              </button>
              <button type="button" className="btn btn-success btn-sm" onClick={onClose}>
                {t('glossy_skin.done')}
              </button>
            </div>
          </div>
        ) : plan && !plan.supported ? (
          <div className="mx-auto my-8 w-full max-w-2xl rounded-2xl border border-warning/30 bg-warning/10 p-5 text-sm">
            {plan.unsupported_reason ?? t('glossy_skin.unsupported_game')}
          </div>
        ) : (
          <>
            <div className="flex min-h-0 flex-1 overflow-hidden">
              <VariantsSidebar
                manifest={variants.manifest}
                existingModVariants={existingModVariants}
                activeModVariant={activeModVariant}
                activeVariantId={variants.activeVariantId}
                isActiveDirty={variantDirty}
                busy={studio.busy || variants.busy}
                onSelectOriginal={handleSelectOriginal}
                onSelectModVariant={handleSelectModVariant}
                onSelectVariant={handleSelectVariant}
                onStartNewVariant={handleStartNewVariant}
                onRenameVariant={handleRenameVariant}
                onDeleteVariant={handleDeleteVariant}
                onSaveHotkeys={handleSaveHotkeys}
              />

              <div className="flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden bg-base-200/35">
                <div className="relative min-h-[260px] w-full flex-1 overflow-hidden">
                  <StudioViewportStage
                    gameId={gameId}
                    folderPath={folderPath}
                    folderName={folderName}
                    plan={plan}
                    activeViewport={activeViewport}
                    show3dPreview={studio.show3dPreview}
                    live3dConfig={live3dConfig}
                    isRestoreNormal={studio.isRestoreNormal}
                    previewLightMaps={studio.previewLightMaps}
                    meshGeometryOverrides={bodyShape.meshOverrides}
                    previewToggleVars={previewToggleVars}
                    jiggleIntensity={bodyShape.params.chest_jiggle ?? 0}
                    inspectMode={inspectMode}
                    compareOriginal={compareOriginal}
                    downloadingFace={studio.downloadingFace}
                    previewLoading={studio.previewLoading}
                    bodyPreviewLoading={bodyShape.previewLoading}
                    activeMediaEntry={activeMediaEntry}
                    mediaPreviewSrc={mediaPreviewSrc}
                    mediaTransformedUrl={mediaTransformedUrl}
                    canCompareMedia={canCompareMedia}
                    showCompare={studio.showCompare}
                    showingMediaCompare={showingMediaCompare}
                    splitPct={splitPct}
                    activeTab={studio.activeTab}
                    uvPickBusy={studio.uvPickBusy}
                    onToggleInspectMode={handleToggleInspectMode}
                    onPickMesh={handlePickMesh}
                    pickedInspectHit={pickedInspectHit}
                    onInspectSelectUv={handleInspectSelectUv}
                    onInspectExcludeUv={handleInspectExcludeUv}
                    onInspectOpenTexture={handleInspectOpenTexture}
                    onDismissInspectHit={handleDismissInspectHit}
                    onToggleCompareOriginal={handleToggleCompareOriginal}
                    onLightingPresetChange={setLightingPreset}
                    onDownloadFace={studio.handleDownloadFace}
                    onViewportHandle={handleViewportHandle}
                    onToggleShowCompare={handleToggleShowCompare}
                    onPickUv={handlePickUvEvent}
                    onChangeSplitPct={setSplitPct}
                  />
                </div>

                <ViewportMediaStrip
                  plan={plan}
                  busy={studio.busy}
                  isRestoreNormal={studio.isRestoreNormal}
                  show3dPreview={studio.show3dPreview}
                  activeViewport={activeViewport}
                  selectedPaths={studio.selectedPaths}
                  onSelectViewport={handleSelectViewport}
                  onTogglePath={studio.togglePath}
                />
              </div>

              <div className="flex min-h-0 w-[380px] shrink-0 flex-col border-l border-base-content/10 bg-base-100 xl:w-[420px]">
                <StudioInspectorAccordion
                  gameId={gameId}
                  folderPath={folderPath}
                  folderName={folderName}
                  plan={plan}
                  studio={studio}
                  bodyShape={bodyShape}
                  partsKeys={partsKeys}
                  modDoctor={modDoctor}
                  activeRecipeId={activeRecipeId}
                  activeSavedVariant={activeSavedVariant}
                  activeEntryHasPairedDiffuse={activeEntryHasPairedDiffuse}
                  viewportHandleRef={viewportHandleRef}
                  t={t}
                  onSelectTab={handleSelectTab}
                  onPushUndo={history.pushUndo}
                  onRecordBurst={history.recordBurst}
                  onMarkDirty={markDirtyState}
                  onMarkClean={markCleanState}
                  onApplyRecipeWithBody={handleApplyRecipeWithBody}
                  onSaveRecipeWithBody={handleSaveRecipeWithBody}
                  onBodyParamsChange={handleBodyParamsChange}
                  onBodyPreset={handleBodyPreset}
                  onBodyReset={handleBodyReset}
                  onRestoreAll={handleRestoreAll}
                  onAutoVariantMutated={handleAutoVariantMutated}
                  onOpenMerger={handleOpenMerger}
                />
              </div>
            </div>

            <StudioFooter
              activeTab={studio.activeTab}
              plan={plan}
              busy={studio.busy || bodyShape.busy || variants.busy}
              isRestoreNormal={studio.isRestoreNormal && bodyShape.isNeutral && !activeSavedVariant}
              isPrimaryDisabled={isPrimaryDisabled}
              primaryLabel={isBodyOnlyApply ? t('glossy_skin.body_apply_button') : primaryLabel}
              variantMode={studio.variantMode}
              variantHotkey={studio.variantHotkey}
              hasActiveSavedVariant={Boolean(activeSavedVariant)}
              hasSavedVariants={(variants.manifest.variants ?? []).length > 0}
              onChangeVariantMode={(next) => {
                markDirtyState();
                studio.setVariantMode(next);
              }}
              onChangeVariantHotkey={(next) => {
                markDirtyState();
                studio.setVariantHotkey(next);
              }}
              onRevert={() => void studio.handleRevert()}
              onApply={() => {
                void (async () => {
                  if (activeSavedVariant) {
                    await handleSaveCurrentVariant(activeSavedVariant.id, activeSavedVariant.name);
                    return;
                  }
                  if (isBodyOnlyApply) {
                    const bodyOk = await bodyShape.handleApply();
                    if (bodyOk) markCleanState();
                    return;
                  }
                  const willAlsoApplyBody = !studio.isRestoreNormal && !bodyShape.isNeutral;
                  const studioOk = await studio.handleApply({ suppressNotify: willAlsoApplyBody });
                  if (!studioOk) return;
                  if (willAlsoApplyBody) {
                    const bodyOk = await bodyShape.handleApply({ silent: true });
                    if (!bodyOk) {
                      studio.setAppliedSuccess(null);
                      studio.emitMutated();
                      return;
                    }
                  }
                  markCleanState();
                })();
              }}
            />
          </>
        )}
      </div>
      {mergerOpen && (
        <ModMergerModal
          open
          gameId={gameId}
          initialSources={folderPath ? [folderPath] : []}
          defaultOutputName={folderName ? `${folderName}_Merged` : 'MergedPack'}
          onClose={() => setMergerOpen(false)}
        />
      )}
    </dialog>,
    document.body,
  );
}
