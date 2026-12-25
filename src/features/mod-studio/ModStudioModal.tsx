import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { open as openDialog } from '@tauri-apps/plugin-dialog';
import { CheckCircle2, Loader2 } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { BodyShapeParams, StudioVariantEntry } from '@/shared/api/tauri/bindings.gen';
import {
  loadPersistedLightingConfig,
  type LightingPresetId,
  type Mod3dPickedMesh,
  type WebGpuViewportHandle,
} from '@/features/mod-3d-viewer/@x/mod-studio';
import { ModMergerModal } from '@/features/mod-merger/@x/mod-studio';
import { isEditableTarget } from '@/shared/lib/isEditableTarget';
import { toast } from '@/shared/ui/toast';
import { BodyShapeTab } from './components/BodyShapeTab';
import { FixToolsTab } from './components/FixToolsTab';
import { LooksTab } from './components/LooksTab';
import { PartsKeysTab } from './components/PartsKeysTab';
import type { StudioRecipePreset } from './components/presetStorage';
import { RecolorTab } from './components/RecolorTab';
import { SkinTab } from './components/SkinTab';
import { StudioAccordion, type AccordionSectionItem } from './components/StudioAccordion';
import { ACCORDION_META } from './components/studioAccordionMeta';
import { isPresetLevel, LEVEL_DEFAULTS } from './components/studioConstants';
import { StudioFooter } from './components/StudioFooter';
import { StudioHeader } from './components/StudioHeader';
import { StudioViewportStage } from './components/StudioViewportStage';
import { VariantsSidebar } from './components/VariantsSidebar';
import { ViewportMediaStrip } from './components/ViewportMediaStrip';
import { WetClothTab } from './components/WetClothTab';
import { useBodyShapeController, type BodyShapePresetDef } from './hooks/useBodyShapeController';
import { normalizeOutfit, useMaterialStudioController } from './hooks/useMaterialStudioController';
import { useModDoctorController } from './hooks/useModDoctorController';
import { usePartsKeysController } from './hooks/usePartsKeysController';
import { useVariantsController } from './hooks/useVariantsController';

interface ModStudioModalProps {
  open: boolean;
  gameId: string;
  folderPath: string;
  folderName: string;
  onClose: () => void;
  onMutated?: () => void;
}

const MAX_BODY_HISTORY = 20;
const MAX_SOURCE_STACK = 40;
type UndoSource = 'studio' | 'body';

function pickUndoSource(
  stack: UndoSource[],
  hasBody: boolean,
  hasStudio: boolean,
): UndoSource | null {
  const last = stack[stack.length - 1];
  if (last === 'body' && hasBody) return 'body';
  if (last === 'studio' && hasStudio) return 'studio';
  if (hasBody) return 'body';
  if (hasStudio) return 'studio';
  return null;
}

function moveStackEntry(from: UndoSource[], to: UndoSource[], source: UndoSource): UndoSource[] {
  const idx = from.lastIndexOf(source);
  if (idx >= 0) from.splice(idx, 1);
  return [...to.slice(-(MAX_SOURCE_STACK - 1)), source];
}

function activeLayersOf(
  recolor: { target: string; target_hex: string; strength?: number },
  layers?: { target: string; target_hex: string; strength?: number }[],
) {
  if (layers && layers.length > 0) return layers.filter((l) => l.target !== 'off');
  return recolor.target !== 'off' ? [recolor] : [];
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
  const [inspectMode, setInspectMode] = useState(false);
  const [compareOriginal, setCompareOriginal] = useState(false);
  const [lightingPreset, setLightingPreset] = useState<LightingPresetId>('studio');
  const [activeViewport, setActiveViewport] = useState<'3d' | string>('3d');
  const [splitPct, setSplitPct] = useState(50);
  const [confirmDiscardOpen, setConfirmDiscardOpen] = useState(false);
  const [mergerOpen, setMergerOpen] = useState(false);
  const [bodyHistoryCounts, setBodyHistoryCounts] = useState({ past: 0, future: 0 });
  const [slotSummaries, setSlotSummaries] = useState<{ A: string | null; B: string | null }>({
    A: null,
    B: null,
  });
  const [variantDirty, setVariantDirty] = useState(false);
  const viewportHandleRef = useRef<WebGpuViewportHandle | null>(null);
  const bodySnapSlotsRef = useRef<{ A: BodyShapeParams | null; B: BodyShapeParams | null }>({
    A: null,
    B: null,
  });
  const bodyPastRef = useRef<BodyShapeParams[]>([]);
  const bodyFutureRef = useRef<BodyShapeParams[]>([]);
  const bodyBurstRef = useRef<number>(0);
  const undoSourceStackRef = useRef<UndoSource[]>([]);
  const redoSourceStackRef = useRef<UndoSource[]>([]);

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

  useEffect(() => {
    setConfirmDiscardOpen(false);
    setCompareOriginal(false);
    setInspectMode(false);
    setActiveViewport('3d');
    setVariantDirty(false);
    bodyPastRef.current = [];
    bodyFutureRef.current = [];
    bodyBurstRef.current = 0;
    undoSourceStackRef.current = [];
    redoSourceStackRef.current = [];
    bodySnapSlotsRef.current = { A: null, B: null };
    setBodyHistoryCounts({ past: 0, future: 0 });
    setSlotSummaries({ A: null, B: null });
  }, [open, gameId, folderPath]);

  const recordStudioHistory = useCallback(() => {
    undoSourceStackRef.current = [
      ...undoSourceStackRef.current.slice(-(MAX_SOURCE_STACK - 1)),
      'studio',
    ];
    redoSourceStackRef.current = [];
  }, []);

  const recordBodyHistory = useCallback((prevParams: BodyShapeParams, immediate = false) => {
    const now = Date.now();
    if (!immediate && now - bodyBurstRef.current < 350) {
      bodyBurstRef.current = now;
      return;
    }
    bodyBurstRef.current = now;
    bodyPastRef.current = [
      ...bodyPastRef.current.slice(-(MAX_BODY_HISTORY - 1)),
      { ...prevParams },
    ];
    bodyFutureRef.current = [];
    undoSourceStackRef.current = [
      ...undoSourceStackRef.current.slice(-(MAX_SOURCE_STACK - 1)),
      'body',
    ];
    redoSourceStackRef.current = [];
    setBodyHistoryCounts({ past: bodyPastRef.current.length, future: 0 });
    setVariantDirty(true);
  }, []);

  const handleBodyParamsChange = useCallback(
    (updater: (prev: BodyShapeParams) => BodyShapeParams) => {
      bodyShape.setParams((prev) => {
        recordBodyHistory(prev);
        return updater(prev);
      });
    },
    [bodyShape, recordBodyHistory],
  );

  const handleBodyPreset = useCallback(
    (preset: BodyShapePresetDef) => {
      recordBodyHistory(bodyShape.params, true);
      bodyShape.applyPreset(preset);
    },
    [bodyShape, recordBodyHistory],
  );

  const handleBodyReset = useCallback(() => {
    recordBodyHistory(bodyShape.params, true);
    bodyShape.resetSliders();
  }, [bodyShape, recordBodyHistory]);

  const canUndo = studio.canUndo || bodyHistoryCounts.past > 0;
  const canRedo = studio.canRedo || bodyHistoryCounts.future > 0;

  const handleUnifiedUndo = useCallback(() => {
    const source = pickUndoSource(
      undoSourceStackRef.current,
      bodyPastRef.current.length > 0,
      studio.canUndo,
    );
    if (!source) return;
    redoSourceStackRef.current = moveStackEntry(
      undoSourceStackRef.current,
      redoSourceStackRef.current,
      source,
    );
    if (source === 'studio') {
      studio.handleUndo();
    } else {
      const prev = bodyPastRef.current.pop()!;
      bodyFutureRef.current = [
        { ...bodyShape.params },
        ...bodyFutureRef.current.slice(0, MAX_BODY_HISTORY - 1),
      ];
      bodyShape.setParams(prev);
      setBodyHistoryCounts({
        past: bodyPastRef.current.length,
        future: bodyFutureRef.current.length,
      });
    }
    if (bodyPastRef.current.length === 0 && !undoSourceStackRef.current.includes('studio')) {
      setVariantDirty(false);
    }
  }, [bodyShape, studio]);

  const handleUnifiedRedo = useCallback(() => {
    const source = pickUndoSource(
      redoSourceStackRef.current,
      bodyFutureRef.current.length > 0,
      studio.canRedo,
    );
    if (!source) return;
    undoSourceStackRef.current = moveStackEntry(
      redoSourceStackRef.current,
      undoSourceStackRef.current,
      source,
    );
    if (source === 'studio') {
      studio.handleRedo();
      return;
    }
    const next = bodyFutureRef.current.shift()!;
    bodyPastRef.current = [
      ...bodyPastRef.current.slice(-(MAX_BODY_HISTORY - 1)),
      { ...bodyShape.params },
    ];
    bodyShape.setParams(next);
    setBodyHistoryCounts({
      past: bodyPastRef.current.length,
      future: bodyFutureRef.current.length,
    });
  }, [bodyShape, studio]);

  const unsavedCount = partsKeys.dirtyCount + (variantDirty ? 1 : 0);

  const requestClose = useCallback(() => {
    if (unsavedCount > 0 && !confirmDiscardOpen) {
      setConfirmDiscardOpen(true);
      return;
    }
    setConfirmDiscardOpen(false);
    onClose();
  }, [confirmDiscardOpen, onClose, unsavedCount]);

  useEffect(() => {
    if (!open) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (partsKeys.recordingTarget) return;
      const isEditable = isEditableTarget(event.target);
      const isInteractive = Boolean(
        event.target instanceof Element &&
        event.target.closest(
          'button, a, input, select, textarea, [contenteditable="true"], [role="button"], [role="slider"], [role="switch"], [role="tab"], [role="menuitem"], [role="option"], [role="checkbox"], [role="radio"], [role="combobox"], [role="listbox"]',
        ),
      );
      if (event.key === 'Escape') {
        event.preventDefault();
        requestClose();
        return;
      }
      if (isEditable) return;
      const key = event.key.toLowerCase();
      if ((event.ctrlKey || event.metaKey) && key === 'z') {
        event.preventDefault();
        if (event.shiftKey) handleUnifiedRedo();
        else handleUnifiedUndo();
        return;
      }
      if (!event.ctrlKey && !event.metaKey && !event.altKey) {
        if (key === 'r' && studio.show3dPreview && activeViewport === '3d') {
          event.preventDefault();
          viewportHandleRef.current?.resetView();
        } else if (
          key === ' ' &&
          !isInteractive &&
          studio.show3dPreview &&
          activeViewport === '3d'
        ) {
          event.preventDefault();
          setCompareOriginal((prev) => !prev);
        }
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [
    activeViewport,
    handleUnifiedRedo,
    handleUnifiedUndo,
    open,
    partsKeys.recordingTarget,
    requestClose,
    studio.show3dPreview,
  ]);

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

  const handleRestoreAll = () => {
    void (async () => {
      let anyReverted = 0;
      if (studio.plan?.has_any_backup) {
        await studio.handleRevert({ silent: true });
        anyReverted += 1;
      }
      if (bodyShape.plan?.has_any_backup) {
        await bodyShape.handleRevert();
        anyReverted += 1;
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
        setVariantDirty(false);
        studio.setAppliedSuccess({ count: anyReverted, isRevert: true });
      }
    })();
  };

  const handlePickMesh = (hit: Mod3dPickedMesh) => {
    const currentEntries = studio.plan?.entries ?? [];
    const findMatchingEntry = (relPath: string | null) => {
      if (!relPath) return null;
      const norm = relPath.replace(/\\/g, '/').replace(/^\.\//, '').toLowerCase();
      const base = norm.split('/').pop();
      return (
        currentEntries.find((e) => {
          const eNorm = e.rel_path.replace(/\\/g, '/').replace(/^\.\//, '').toLowerCase();
          if (eNorm === norm) return true;
          const eBase = eNorm.split('/').pop();
          return Boolean(base && eBase && eBase === base);
        }) ?? null
      );
    };

    const hint = [hit.label, hit.id, hit.diffuseRelPath ?? '', hit.lightMapRelPath ?? '']
      .join(' ')
      .toLowerCase();
    // Point-and-pick UV directly in 3D when Recolor accordion is open.
    if (studio.activeTab === 'recolor' && hit.uv) {
      const targetMatch =
        findMatchingEntry(hit.lightMapRelPath) ?? findMatchingEntry(hit.diffuseRelPath);
      if (targetMatch) {
        setVariantDirty(true);
        void studio.handlePickUvCoords(targetMatch.rel_path, hit.uv.u, hit.uv.v);
        toast.info(t('glossy_skin.inspect_selected', { part: hit.label || hit.id }));
        return;
      }
    }
    if (hint.includes('face')) {
      const match = findMatchingEntry(hit.diffuseRelPath) ?? findMatchingEntry(hit.lightMapRelPath);
      if (match) studio.handleSelectPreviewPath(match.rel_path);
      studio.setActiveTab('skin');
    } else if (hint.includes('head') || hint.includes('hair')) {
      studio.setActiveTab('recolor');
      studio.handleChangeRecolorLayers([
        ...studio.recolorLayers.filter((l) => l.target !== 'hair'),
        { target: 'hair', preset: 'blue', target_hex: '#3b82f6', strength: 85 },
      ]);
    } else if (hit.lightMapRelPath) {
      const match = findMatchingEntry(hit.lightMapRelPath);
      if (match) studio.handleSelectPreviewPath(match.rel_path);
      studio.setActiveTab('wet_cloth');
    }
    toast.info(t('glossy_skin.inspect_selected', { part: hit.label || hit.id }));
  };

  const handleApplyRecipeWithBody = (recipe: StudioRecipePreset) => {
    recordStudioHistory();
    studio.handleApplyRecipe(recipe);
    setVariantDirty(true);
    if (recipe.bodyShape) {
      recordBodyHistory(bodyShape.params, true);
      bodyShape.setParams((prev) => ({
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
      void bodyShape.ensureLoaded();
    }
  };

  const handleSaveRecipeWithBody = (name: string) => {
    studio.handleSaveRecipe(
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
  };

  const handleSelectVariant = (variant: StudioVariantEntry) => {
    variants.setActiveVariantId(variant.id);
    setCompareOriginal(false);
    setVariantDirty(false);
    recordStudioHistory();
    studio.applyGlossyParams(variant.glossy_params);
    if (variant.body_params) {
      bodyShape.setParams(variant.body_params);
      void bodyShape.ensureLoaded();
    } else {
      bodyShape.resetSliders();
    }
  };

  const handleSaveCurrentVariant = async (id: string | null, name: string) => {
    if (studio.selectedPaths.size === 0 && bodyShape.isNeutral) {
      toast.info(t('glossy_skin.variant_empty_error'));
      return;
    }
    await variants.upsert({
      id,
      name,
      glossy_params: studio.buildParams(),
      body_params: bodyShape.isNeutral ? null : bodyShape.params,
      target_paths: Array.from(studio.selectedPaths),
      body_paths: Array.from(bodyShape.selectedPaths),
    });
    setVariantDirty(false);
  };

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
                  : 'Custom',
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
  const isPrimaryDisabled =
    studio.busy ||
    variants.busy ||
    !plan?.supported ||
    studio.missingCustomUvSeed ||
    (activeSavedVariant
      ? studio.selectedPaths.size === 0 && bodyShape.isNeutral
      : studio.isRestoreNormal
        ? !plan.has_any_backup
        : studio.selectedPaths.size === 0);

  const formatCurrentSummary = () => {
    const parts: string[] = [];
    if (studio.level !== 'none') {
      parts.push(isPresetLevel(studio.level) ? LEVEL_DEFAULTS[studio.level].shortLabel : 'Custom');
    }
    if (studio.skinTanAmount !== 0) {
      parts.push(
        `Tan ${studio.skinTanAmount > 0 ? `+${studio.skinTanAmount}` : studio.skinTanAmount}%`,
      );
    }
    if (studio.wetFx.preset !== 'off') parts.push('Wet');
    if (studio.outfitFinish !== 'off') parts.push(studio.outfitFinish);
    if (studio.stockingSheer > 0) parts.push(`Stocking ${studio.stockingSheer}%`);
    if (studio.recolorLayers.some((l) => l.target !== 'off') || studio.recolor.target !== 'off') {
      parts.push('Color');
    }
    if (!bodyShape.isNeutral) parts.push('Body');
    return parts.length > 0 ? parts.join(' · ') : t('glossy_skin.active_normal');
  };

  const activeRecipeId =
    studio.recipes.find((recipe) => {
      const recipeLayers = activeLayersOf(recipe.recolor, recipe.recolorLayers);
      const curLayers = activeLayersOf(studio.recolor, studio.recolorLayers);
      const layersMatch =
        recipeLayers.length === curLayers.length &&
        recipeLayers.every((rl) =>
          curLayers.some(
            (cl) =>
              cl.target === rl.target &&
              cl.target_hex.toLowerCase() === rl.target_hex.toLowerCase(),
          ),
        );
      const { outfitFinish: recipeOutfit, stockingSheer: recipeSheer } = normalizeOutfit(
        recipe.outfitFinish,
        recipe.stockingSheer,
      );
      const matMatch =
        recipe.level === studio.level &&
        recipe.skinTanAmount === studio.skinTanAmount &&
        recipe.skinTanUndertone === studio.skinTanUndertone &&
        recipe.wetFx.preset === studio.wetFx.preset &&
        recipeOutfit === studio.outfitFinish &&
        recipeSheer === studio.stockingSheer &&
        layersMatch;
      if (!matMatch) return false;
      if (!recipe.bodyShape) return bodyShape.isNeutral;
      return (
        recipe.bodyShape.chest === (bodyShape.params.chest ?? 0) &&
        recipe.bodyShape.waist_belly === (bodyShape.params.waist_belly ?? 0) &&
        recipe.bodyShape.hips === (bodyShape.params.hips ?? 0) &&
        recipe.bodyShape.thighs === (bodyShape.params.thighs ?? 0)
      );
    })?.id ?? null;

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

  const activeColorSummary = (() => {
    const list =
      studio.recolorLayers.length > 0
        ? studio.recolorLayers.filter((l) => l.target !== 'off' && l.strength > 0)
        : studio.recolor.target !== 'off'
          ? [studio.recolor]
          : [];
    if (list.length === 0) return null;
    return list.map((l) => t(`glossy_skin.recolor_target_${l.target}`)).join(' + ');
  })();

  const skinSummary = (() => {
    const parts: string[] = [];
    if (studio.level !== 'none') {
      parts.push(isPresetLevel(studio.level) ? LEVEL_DEFAULTS[studio.level].shortLabel : 'Custom');
    }
    if (studio.skinTanAmount !== 0) {
      parts.push(
        `Tan ${studio.skinTanAmount > 0 ? `+${studio.skinTanAmount}` : studio.skinTanAmount}%`,
      );
    }
    return parts.length > 0 ? parts.join(' · ') : null;
  })();

  const markDirty =
    <A extends unknown[]>(fn: (...args: A) => void) =>
    (...args: A) => {
      setVariantDirty(true);
      fn(...args);
    };
  const resetTabWithHistory = (tab: 'skin' | 'wet_cloth' | 'recolor') => () => {
    recordStudioHistory();
    setVariantDirty(true);
    studio.handleResetTab(tab);
  };

  const accordionSections: AccordionSectionItem[] = [
    {
      id: 'looks',
      ...ACCORDION_META.looks,
      content: (
        <LooksTab
          busy={studio.busy}
          recipes={studio.recipes}
          activeRecipeId={activeRecipeId}
          onApplyRecipe={handleApplyRecipeWithBody}
          onSaveRecipe={handleSaveRecipeWithBody}
          onDeleteRecipe={studio.handleDeleteRecipe}
          onExportRecipes={studio.handleExportRecipes}
          onImportRecipes={(file) => void studio.handleImportRecipes(file)}
        />
      ),
    },
    {
      id: 'skin',
      ...ACCORDION_META.skin,
      hasDot: studio.level !== 'none' || studio.skinTanAmount !== 0 || studio.skinContourAmount > 0,
      summary: skinSummary,
      content: (
        <SkinTab
          plan={plan}
          busy={studio.busy}
          isRestoreNormal={studio.isRestoreNormal}
          showPreviewSphere
          level={studio.level}
          finish={studio.finish}
          sphereStrength={studio.sphereStrength}
          skinTanAmount={studio.skinTanAmount}
          skinContourAmount={studio.skinContourAmount}
          skinTanUndertone={studio.skinTanUndertone}
          autoSyncFace={studio.autoSyncFace}
          preserveBlush={studio.preserveBlush}
          subtleFaceGloss={studio.subtleFaceGloss}
          scope={studio.scope}
          blackEdgeSuppression={studio.blackEdgeSuppression}
          downloadingFace={studio.downloadingFace}
          importingFace={studio.importingFace}
          onSelectLevel={(lv) => {
            recordStudioHistory();
            setVariantDirty(true);
            studio.handleSelectLevel(lv);
          }}
          onSetLevelOff={markDirty(() => studio.setLevel('none'))}
          onSetFinish={markDirty(studio.setFinish)}
          onSetSkinTanAmount={markDirty(studio.setSkinTanAmount)}
          onSetSkinContourAmount={markDirty(studio.setSkinContourAmount)}
          onSetSkinTanUndertone={markDirty(studio.setSkinTanUndertone)}
          onSetAutoSyncFace={markDirty(studio.setAutoSyncFace)}
          onSetPreserveBlush={markDirty(studio.setPreserveBlush)}
          onSetSubtleFaceGloss={markDirty(studio.setSubtleFaceGloss)}
          onSetScope={markDirty(studio.setScope)}
          onSetBlackEdgeSuppression={markDirty(studio.setBlackEdgeSuppression)}
          onDownloadFace={() => void studio.handleDownloadFace()}
          onImportFaceAuto={() => void studio.handleImportFace(null, folderName)}
          onImportFaceFolder={() => {
            void (async () => {
              try {
                const selected = await openDialog({ directory: true, multiple: false });
                if (typeof selected === 'string') {
                  await studio.handleImportFace(selected, folderName);
                }
              } catch {
                // User cancelled or dialog unavailable.
              }
            })();
          }}
          onResetTab={resetTabWithHistory('skin')}
        />
      ),
    },
    {
      id: 'wet_cloth',
      ...ACCORDION_META.wet_cloth,
      hasDot:
        studio.wetFx.preset !== 'off' || studio.outfitFinish !== 'off' || studio.stockingSheer > 0,
      summary:
        studio.wetFx.preset !== 'off'
          ? t(`glossy_skin.wet_${studio.wetFx.preset}`)
          : studio.outfitFinish !== 'off'
            ? t(`glossy_skin.outfit_${studio.outfitFinish}`)
            : studio.stockingSheer > 0
              ? `${t('glossy_skin.outfit_stocking_sheen')} ${studio.stockingSheer}%`
              : null,
      content: (
        <WetClothTab
          busy={studio.busy}
          hasEntries={Boolean(plan?.entries.length)}
          hasUnmatchedNormalMap={Boolean(plan?.has_unmatched_normal_map)}
          wetFx={studio.wetFx}
          outfitFinish={studio.outfitFinish}
          stockingTintHex={studio.stockingTintHex}
          stockingSheer={studio.stockingSheer}
          clusterK={studio.clusterK}
          clusterResult={studio.clusterResult}
          clusterBusy={studio.clusterBusy}
          selectedClusterIds={studio.selectedClusterIds}
          onChangeWetFx={markDirty(studio.setWetFx)}
          onChangeOutfitFinish={markDirty(studio.setOutfitFinish)}
          onChangeStockingTintHex={markDirty(studio.setStockingTintHex)}
          onChangeStockingSheer={markDirty(studio.setStockingSheer)}
          onChangeClusterK={studio.handleChangeClusterK}
          onDetectClusters={() => void studio.handleDetectClusters()}
          onToggleCluster={studio.handleToggleCluster}
          onClearClusters={studio.handleClearClusters}
          onResetTab={resetTabWithHistory('wet_cloth')}
        />
      ),
    },
    {
      id: 'recolor',
      ...ACCORDION_META.recolor,
      hasDot: Boolean(activeColorSummary),
      summary: activeColorSummary,
      content: (
        <RecolorTab
          busy={studio.busy}
          recolor={studio.recolor}
          recolorLayers={studio.recolorLayers}
          uvTolerance={studio.uvTolerance}
          uvPickResult={studio.uvPickResult}
          hasCustomUvSeed={studio.customUvSeed !== null}
          hasPairedDiffuse={activeEntryHasPairedDiffuse}
          activeUvLayerIdx={studio.activeUvLayerIdx}
          onSelectUvLayerIdx={studio.setActiveUvLayerIdx}
          onChangeRecolor={markDirty(studio.handleChangeRecolor)}
          onChangeRecolorLayers={markDirty(studio.handleChangeRecolorLayers)}
          onChangeUvTolerance={studio.setUvTolerance}
          onResetTab={resetTabWithHistory('recolor')}
        />
      ),
    },
    {
      id: 'body_shape',
      ...ACCORDION_META.body_shape,
      hasDot: !bodyShape.isNeutral || Boolean(bodyShape.plan?.has_any_backup),
      summary: !bodyShape.isNeutral ? t('glossy_skin.active_custom') : null,
      content: (
        <BodyShapeTab
          plan={bodyShape.plan}
          loading={bodyShape.loading}
          busy={bodyShape.busy}
          params={bodyShape.params}
          selectedPaths={bodyShape.selectedPaths}
          isNeutral={bodyShape.isNeutral}
          editingSavedVariant={Boolean(activeSavedVariant)}
          onChangeParams={handleBodyParamsChange}
          onApplyPreset={handleBodyPreset}
          onReset={handleBodyReset}
          onTogglePath={bodyShape.togglePath}
          onTestJiggle={() => viewportHandleRef.current?.triggerJiggleImpulse?.(0.85)}
          onApply={() => {
            setVariantDirty(false);
            void bodyShape.handleApply();
          }}
          onRevert={() => void bodyShape.handleRevert()}
        />
      ),
    },
    {
      id: 'parts_keys',
      ...ACCORDION_META.parts_keys,
      hasDot: partsKeys.dirtyCount > 0,
      summary: partsKeys.dirtyCount > 0 ? `${partsKeys.dirtyCount}` : null,
      content: (
        <PartsKeysTab
          prefs={partsKeys.prefs}
          loading={partsKeys.loading}
          busy={partsKeys.busy}
          drafts={partsKeys.drafts}
          dirtyCount={partsKeys.dirtyCount}
          recordingTarget={partsKeys.recordingTarget}
          onStartRecord={partsKeys.setRecordingTarget}
          onRebindKey={(cycle, nextKey, field) => {
            void partsKeys.handleRebindKey(cycle, nextKey, field);
          }}
          onChangeDraft={partsKeys.setVarDraft}
          onSaveDefaults={() => void partsKeys.handleSaveDefaults()}
          onEnablePersist={() => void partsKeys.handleEnablePersist()}
          onRestoreOrig={() => void partsKeys.handleRestoreOrig()}
          onApplyKeybindGuard={(options) => void partsKeys.handleApplyKeybindGuard(options)}
        />
      ),
    },
    {
      id: 'fix_tools',
      ...ACCORDION_META.fix_tools,
      content: (
        <FixToolsTab
          gameId={gameId}
          folderPath={folderPath}
          plan={plan}
          bodyPlan={bodyShape.plan}
          prefs={partsKeys.prefs}
          texPlan={modDoctor.texPlan}
          texBackup={modDoctor.texBackup}
          loading={modDoctor.loading}
          busy={studio.busy || bodyShape.busy || partsKeys.busy || modDoctor.busy}
          downloadingFace={studio.downloadingFace}
          onRescan={() => {
            void modDoctor.scan();
            void bodyShape.ensureLoaded();
            void partsKeys.reloadPrefs();
          }}
          onDownloadFace={() => void studio.handleDownloadFace()}
          onEnablePersist={() => void partsKeys.handleEnablePersist()}
          onOptimize2k={() => void modDoctor.handleOptimize2k()}
          onRestoreTextures={() => void modDoctor.handleRestoreTextures()}
          onRestoreAll={handleRestoreAll}
          onOpenMerger={() => setMergerOpen(true)}
        />
      ),
    },
  ];

  return createPortal(
    <dialog
      open
      aria-label={t('glossy_skin.title')}
      className="fixed inset-0 z-[var(--workspace-layer-modal)] m-0 flex h-screen max-h-none w-screen max-w-none flex-col overflow-hidden bg-base-100 p-0 text-base-content"
      onCancel={(event) => {
        event.preventDefault();
        if (!partsKeys.recordingTarget) requestClose();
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
          canUndo={canUndo}
          canRedo={canRedo}
          snapshotASummary={slotSummaries.A}
          snapshotBSummary={slotSummaries.B}
          activeSlot={studio.activeSlot}
          compareOriginal={compareOriginal}
          show3dPreview={studio.show3dPreview}
          downloadingFace={studio.downloadingFace}
          onDownloadFace={() => void studio.handleDownloadFace()}
          onUndo={handleUnifiedUndo}
          onRedo={handleUnifiedRedo}
          onLoadSlot={(slot) => {
            const hasStudioSlot =
              slot === 'A' ? Boolean(studio.snapshotA) : Boolean(studio.snapshotB);
            if (hasStudioSlot) recordStudioHistory();
            studio.handleLoadSlot(slot);
            const savedBody = bodySnapSlotsRef.current[slot];
            if (savedBody) bodyShape.setParams(savedBody);
          }}
          onSaveSlot={(slot) => {
            studio.handleSaveSlot(slot);
            bodySnapSlotsRef.current[slot] = { ...bodyShape.params };
            const summary = formatCurrentSummary();
            setSlotSummaries((prev) => ({ ...prev, [slot]: summary }));
          }}
          onToggleCompareOriginal={() => setCompareOriginal((prev) => !prev)}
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
              {/* Left Rail: Multi-Variant List + Cycle Hotkeys */}
              <VariantsSidebar
                manifest={variants.manifest}
                existingModVariants={existingModVariants}
                activeModVariant={activeModVariant}
                activeVariantId={variants.activeVariantId}
                isActiveDirty={variantDirty}
                busy={studio.busy || variants.busy}
                onSelectOriginal={() => {
                  variants.setActiveVariantId('original');
                  setCompareOriginal(true);
                  setVariantDirty(false);
                  if (studio.show3dPreview) setActiveViewport('3d');
                }}
                onSelectModVariant={(folder) => {
                  const first = plan?.entries.find((e) =>
                    e.rel_path.replace(/\\/g, '/').startsWith(`${folder}/`),
                  );
                  if (first) {
                    setActiveViewport(first.rel_path);
                    studio.handleSelectPreviewPath(first.rel_path);
                    studio.setShowCompare(false);
                  }
                }}
                onSelectVariant={handleSelectVariant}
                onStartNewVariant={(name) => void handleSaveCurrentVariant(null, name)}
                onRenameVariant={(v, nextName) =>
                  void variants.upsert({
                    id: v.id,
                    name: nextName,
                    glossy_params: v.glossy_params,
                    body_params: v.body_params ?? null,
                    target_paths: v.target_paths ?? [],
                    body_paths: v.body_paths ?? [],
                  })
                }
                onDeleteVariant={(id) => {
                  void (async () => {
                    const remaining = (variants.manifest.variants ?? []).filter((v) => v.id !== id);
                    const wasActive = variants.activeVariantId === id;
                    await variants.remove(id);
                    if (wasActive) {
                      const nextVar = remaining[0];
                      if (nextVar) {
                        handleSelectVariant(nextVar);
                      } else {
                        setCompareOriginal(true);
                        setVariantDirty(false);
                        bodyShape.resetSliders();
                      }
                    }
                  })();
                }}
                onSaveHotkeys={(k, b) => void variants.saveHotkeys(k, b)}
              />

              {/* Center: Main Viewport (3D or Full-Size DDS Mask/UV) + Mini-Card Strip */}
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
                    onToggleInspectMode={() => setInspectMode((prev) => !prev)}
                    onPickMesh={handlePickMesh}
                    onToggleCompareOriginal={() => setCompareOriginal((prev) => !prev)}
                    onLightingPresetChange={setLightingPreset}
                    onDownloadFace={() => studio.handleDownloadFace()}
                    onViewportHandle={(handle) => {
                      viewportHandleRef.current = handle;
                    }}
                    onToggleShowCompare={() => studio.setShowCompare((prev) => !prev)}
                    onPickUv={(e) => void studio.handlePickUv(e)}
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
                  onSelectViewport={(target) => {
                    setActiveViewport(target);
                    studio.setShowCompare(false);
                    if (target !== '3d') studio.handleSelectPreviewPath(target);
                  }}
                  onTogglePath={studio.togglePath}
                />
              </div>

              {/* Right Panel: Single-Open Accordion Inspector */}
              <div className="flex min-h-0 w-[380px] shrink-0 flex-col border-l border-base-content/10 bg-base-100 xl:w-[420px]">
                <StudioAccordion
                  activeTab={studio.activeTab}
                  hasZzmiSlotfix={Boolean(plan?.has_zzmi_slotfix)}
                  sections={accordionSections}
                  onSelectTab={(tab) => {
                    studio.setActiveTab(tab);
                    if (tab === 'body_shape') {
                      studio.setShow3dPreview(true);
                      setActiveViewport('3d');
                    }
                  }}
                />
              </div>
            </div>

            <StudioFooter
              activeTab={studio.activeTab}
              plan={plan}
              busy={studio.busy || variants.busy}
              isRestoreNormal={studio.isRestoreNormal && !activeSavedVariant}
              isPrimaryDisabled={isPrimaryDisabled}
              primaryLabel={primaryLabel}
              variantMode={studio.variantMode}
              variantHotkey={studio.variantHotkey}
              hasActiveSavedVariant={Boolean(activeSavedVariant)}
              hasSavedVariants={(variants.manifest.variants ?? []).length > 0}
              onChangeVariantMode={studio.setVariantMode}
              onChangeVariantHotkey={studio.setVariantHotkey}
              onRevert={() => void studio.handleRevert()}
              onApply={() => {
                void (async () => {
                  if (activeSavedVariant) {
                    await handleSaveCurrentVariant(activeSavedVariant.id, activeSavedVariant.name);
                    return;
                  }
                  await studio.handleApply();
                  if (!studio.isRestoreNormal && !bodyShape.isNeutral) {
                    await bodyShape.handleApply({ silent: true });
                  }
                  setVariantDirty(false);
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
