import { type SetStateAction, useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { invalidateMod3dSceneCache } from '@/features/mod-3d-viewer/@x/mod-studio';
import { commands } from '@/shared/api/tauri/bindings';
import type {
  BlackEdgeSuppression,
  CustomUvSeed,
  GlossyActiveState,
  GlossyPreset,
  GlossyPreviewPlan,
  GlossyScope,
  GlossySkinParams,
  MaterialClusterInfo,
  MaterialSegmentResult,
  OutfitFinishPreset,
  RecolorParams,
  SkinTanUndertone,
  UvPickResult,
  WetFxParams,
} from '@/shared/api/tauri/bindings.gen';
import { formatAppError } from '@/shared/lib/appError';
import { toast } from '@/shared/ui/toast';
import type { StudioRecipePreset } from '../components/presetStorage';
import {
  DEFAULT_RECOLOR,
  DEFAULT_STOCKING_TINT_HEX,
  DEFAULT_VARIANT_HOTKEY,
  DEFAULT_WET_FX,
  GAME_TYPE_ZZMI,
  isPresetLevel,
  LEVEL_DEFAULTS,
  type GlossyFinish,
  type PresetLevel,
  type StudioTab,
} from '../components/studioConstants';
import { useStudioHistory } from './useStudioHistory';
import { useStudioRecipes } from './useStudioRecipes';

const HAIR_PATH_TOKENS = ['hair', 'head', 'bangs', 'ponytail', 'twintail', 'braid', 'ahoge'];

function isHairEntryPath(relPath: string): boolean {
  const lower = relPath.toLowerCase();
  if (lower.includes('face')) return false;
  return HAIR_PATH_TOKENS.some((tok) => lower.includes(tok));
}

export interface StudioSnapshot {
  level: GlossyPreset;
  finish: GlossyFinish;
  redIntensity: number;
  blueSharpness: number;
  skinTanAmount: number;
  skinContourAmount: number;
  skinTanUndertone: SkinTanUndertone;
  outfitFinish: OutfitFinishPreset;
  stockingTintHex: string;
  stockingSheer: number;
  wetFx: WetFxParams;
  recolor: RecolorParams;
  recolorLayers: RecolorParams[];
  selectedClusterIds: number[];
  customUvSeed: CustomUvSeed | null;
  variantMode: boolean;
  variantHotkey: string;
}

interface StudioControls extends StudioSnapshot {
  autoSyncFace: boolean;
  preserveBlush: boolean;
  subtleFaceGloss: boolean;
  scope: GlossyScope;
  blackEdgeSuppression: BlackEdgeSuppression;
  clusterK: number;
}

const DEFAULT_CONTROLS: StudioControls = {
  level: 'level_3',
  finish: 'smooth',
  redIntensity: 190,
  blueSharpness: 90,
  skinTanAmount: 0,
  skinContourAmount: 0,
  skinTanUndertone: 'warm',
  autoSyncFace: true,
  preserveBlush: true,
  subtleFaceGloss: false,
  scope: 'auto_skin',
  blackEdgeSuppression: 'auto_high',
  outfitFinish: 'off',
  stockingTintHex: DEFAULT_STOCKING_TINT_HEX,
  stockingSheer: 0,
  variantMode: false,
  variantHotkey: DEFAULT_VARIANT_HOTKEY,
  wetFx: DEFAULT_WET_FX,
  recolor: DEFAULT_RECOLOR,
  recolorLayers: [],
  customUvSeed: null,
  clusterK: 4,
  selectedClusterIds: [],
};

function pickSnapshot(c: StudioControls): StudioSnapshot {
  return {
    level: c.level,
    finish: c.finish,
    redIntensity: c.redIntensity,
    blueSharpness: c.blueSharpness,
    skinTanAmount: c.skinTanAmount,
    skinContourAmount: c.skinContourAmount,
    skinTanUndertone: c.skinTanUndertone,
    outfitFinish: c.outfitFinish,
    stockingTintHex: c.stockingTintHex,
    stockingSheer: c.stockingSheer,
    wetFx: c.wetFx,
    recolor: c.recolor,
    recolorLayers: c.recolorLayers,
    selectedClusterIds: c.selectedClusterIds,
    customUvSeed: c.customUvSeed,
    variantMode: c.variantMode,
    variantHotkey: c.variantHotkey,
  };
}

export function normalizeOutfit(
  rawOutfit: OutfitFinishPreset | undefined,
  rawSheer: number | undefined,
): { outfitFinish: OutfitFinishPreset; stockingSheer: number } {
  const outfit = rawOutfit ?? 'off';
  const sheer = rawSheer ?? 0;
  return {
    outfitFinish: outfit === 'stocking_sheen' ? 'off' : outfit,
    stockingSheer: sheer > 0 ? sheer : outfit === 'stocking_sheen' ? 55 : 0,
  };
}

function finishFromFlags(grainy?: boolean, overlay?: boolean): GlossyFinish {
  return grainy ? 'wet' : overlay ? 'pores' : 'smooth';
}

function signedTanAmount(tan?: number, brighten?: number): number {
  return (brighten ?? 0) > 0 ? -(brighten ?? 0) : (tan ?? 0);
}

function controlsFromActiveState(active: GlossyActiveState): StudioControls {
  const recolor = active.recolor ?? DEFAULT_RECOLOR;
  const savedLayers = active.recolor_layers ?? [];
  const recolorLayers =
    savedLayers.length > 0
      ? savedLayers
      : recolor.target !== 'off' && (recolor.strength ?? 0) > 0
        ? [recolor]
        : [];
  const selectedClusterIds = active.selected_cluster_ids?.length
    ? active.selected_cluster_ids
    : active.selected_cluster_id !== null && active.selected_cluster_id !== undefined
      ? [active.selected_cluster_id]
      : [];
  return {
    ...DEFAULT_CONTROLS,
    level: active.preset,
    finish: finishFromFlags(active.grainy, active.skin_texture_overlay),
    redIntensity: active.red_intensity,
    blueSharpness: active.blue_sharpness,
    blackEdgeSuppression: active.black_edge_suppression ?? 'auto_high',
    skinTanAmount: signedTanAmount(active.skin_tan_amount, active.skin_brighten_amount),
    skinContourAmount: active.skin_contour_amount ?? 0,
    skinTanUndertone: active.skin_tan_undertone ?? 'warm',
    autoSyncFace: active.auto_sync_face ?? true,
    preserveBlush: active.preserve_blush ?? true,
    subtleFaceGloss: active.subtle_face_gloss ?? false,
    ...normalizeOutfit(active.outfit_finish, active.stocking_sheer),
    stockingTintHex: active.stocking_tint_hex ?? DEFAULT_STOCKING_TINT_HEX,
    variantMode: Boolean(active.variant_mode),
    variantHotkey: active.variant_hotkey ?? DEFAULT_VARIANT_HOTKEY,
    wetFx: active.wet_fx ?? DEFAULT_WET_FX,
    recolor,
    recolorLayers,
    customUvSeed: active.custom_uv_seed ?? null,
    clusterK: active.cluster_k ?? 4,
    selectedClusterIds,
  };
}

function defaultControlsForGame(gameType: number): StudioControls {
  const def = LEVEL_DEFAULTS.level_3;
  return {
    ...DEFAULT_CONTROLS,
    redIntensity: def.r,
    blueSharpness: gameType !== GAME_TYPE_ZZMI ? def.gimiB : def.zzmiB,
  };
}

function controlsFromParams(prev: StudioControls, p: GlossySkinParams): StudioControls {
  return {
    ...prev,
    level: p.preset,
    scope: p.scope,
    redIntensity: p.red_intensity,
    blueSharpness: p.blue_sharpness,
    finish: finishFromFlags(p.grainy, p.skin_texture_overlay),
    blackEdgeSuppression: p.black_edge_suppression ?? 'auto_high',
    skinTanAmount: signedTanAmount(p.skin_tan_amount, p.skin_brighten_amount),
    skinContourAmount: p.skin_contour_amount ?? 0,
    skinTanUndertone: p.skin_tan_undertone ?? 'warm',
    ...normalizeOutfit(p.outfit_finish, p.stocking_sheer),
    stockingTintHex: p.stocking_tint_hex ?? DEFAULT_STOCKING_TINT_HEX,
    wetFx: p.wet_fx ?? DEFAULT_WET_FX,
    recolor: p.recolor ?? DEFAULT_RECOLOR,
    recolorLayers: p.recolor_layers ?? [],
    customUvSeed: p.custom_uv_seed ?? null,
    selectedClusterIds: p.selected_cluster_ids ?? [],
  };
}

function controlsFromRecipe(
  prev: StudioControls,
  recipe: StudioRecipePreset,
  usesRedAndBlue: boolean,
): StudioControls {
  const cfg = isPresetLevel(recipe.level) ? LEVEL_DEFAULTS[recipe.level] : null;
  const recolorLayers =
    recipe.recolorLayers && recipe.recolorLayers.length > 0
      ? recipe.recolorLayers
      : recipe.recolor.target !== 'off'
        ? [recipe.recolor]
        : [];
  return {
    ...prev,
    level: recipe.level,
    redIntensity: cfg ? cfg.r : prev.redIntensity,
    blueSharpness: cfg ? (usesRedAndBlue ? cfg.gimiB : cfg.zzmiB) : prev.blueSharpness,
    finish: recipe.finish,
    skinTanAmount: recipe.skinTanAmount,
    skinContourAmount: recipe.skinContourAmount,
    skinTanUndertone: recipe.skinTanUndertone,
    ...normalizeOutfit(recipe.outfitFinish, recipe.stockingSheer),
    stockingTintHex: recipe.stockingTintHex ?? DEFAULT_STOCKING_TINT_HEX,
    wetFx: recipe.wetFx,
    recolor: recipe.recolor,
    recolorLayers,
  };
}

function buildGlossyParams(
  c: StudioControls,
  activeRecolorList: RecolorParams[],
): GlossySkinParams {
  return {
    preset: c.level,
    scope: c.scope,
    preserve_shadows: true,
    grainy: c.finish === 'wet',
    red_intensity: c.redIntensity,
    blue_sharpness: c.blueSharpness,
    grain_spread: 24,
    generate_mipmaps: true,
    black_edge_suppression: c.blackEdgeSuppression,
    skin_texture_overlay: c.finish === 'pores',
    skin_tan_amount: Math.max(0, c.skinTanAmount),
    skin_brighten_amount: c.skinTanAmount < 0 ? Math.abs(c.skinTanAmount) : 0,
    skin_contour_amount: c.skinContourAmount,
    skin_tan_undertone: c.skinTanUndertone,
    auto_sync_face: c.autoSyncFace,
    preserve_blush: c.preserveBlush,
    subtle_face_gloss: c.subtleFaceGloss,
    outfit_finish: c.outfitFinish,
    wet_fx: c.wetFx,
    recolor: c.recolor,
    recolor_layers: c.recolorLayers,
    custom_uv_seed: activeRecolorList.some((l) => l.target === 'custom_uv') ? c.customUvSeed : null,
    selected_cluster_id: c.selectedClusterIds[0] ?? null,
    cluster_k: c.clusterK,
    selected_cluster_ids: c.selectedClusterIds,
    stocking_tint_hex: c.stockingSheer > 0 ? c.stockingTintHex : null,
    stocking_sheer: c.stockingSheer,
    variant_mode: c.variantMode,
    variant_hotkey: c.variantMode ? c.variantHotkey : null,
  };
}

function applyUvSeedToLayers(
  layers: RecolorParams[],
  nextSeed: CustomUvSeed,
  activeUvLayerIdx: number,
  createIfMissing: boolean,
): RecolorParams[] {
  const base = createIfMissing ? layers.filter((l) => l.target !== 'off') : layers;
  const uvIndices = base
    .map((l, idx) => (l.target === 'custom_uv' ? idx : -1))
    .filter((idx) => idx >= 0);
  if (uvIndices.length === 0) {
    if (!createIfMissing) return layers;
    return [
      ...base,
      {
        target: 'custom_uv',
        preset: 'custom',
        target_hex: '#a855f7',
        strength: 85,
        custom_uv_seed: nextSeed,
        preserve_metallic: true,
        exclude_mode: false,
      },
    ];
  }
  const targetIdx = uvIndices[Math.min(activeUvLayerIdx, uvIndices.length - 1)]!;
  return base.map((l, idx) => (idx === targetIdx ? { ...l, custom_uv_seed: nextSeed } : l));
}

interface ControllerOptions {
  open: boolean;
  gameId: string;
  folderPath: string;
  onMutated?: () => void;
  t: (key: string, params?: Record<string, unknown>) => string;
}

export function useMaterialStudioController({
  open,
  gameId,
  folderPath,
  onMutated,
  t,
}: ControllerOptions) {
  const [plan, setPlan] = useState<GlossyPreviewPlan | null>(null);
  const [loading, setLoading] = useState(false);
  const [busy, setBusy] = useState(false);
  const [appliedSuccess, setAppliedSuccess] = useState<{
    count: number;
    isRevert: boolean;
  } | null>(null);
  const [downloadingFace, setDownloadingFace] = useState(false);
  const [importingFace, setImportingFace] = useState(false);
  const [selectedPaths, setSelectedPaths] = useState<Set<string>>(() => new Set());
  const [previewPath, setPreviewPath] = useState<string | null>(null);
  const [controls, setControls] = useState<StudioControls>(DEFAULT_CONTROLS);
  const [activeTab, setActiveTab] = useState<StudioTab>('looks');
  const [uvTolerance, setUvTolerance] = useState(0.14);
  const [clusterResult, setClusterResult] = useState<MaterialSegmentResult | null>(null);
  const [clusterBusy, setClusterBusy] = useState(false);
  const [uvPickResult, setUvPickResult] = useState<UvPickResult | null>(null);
  const [uvPickBusy, setUvPickBusy] = useState(false);
  const [activeUvLayerIdx, setActiveUvLayerIdx] = useState(0);
  const [show3dPreview, setShow3dPreview] = useState(true);
  const [showCompare, setShowCompare] = useState(false);
  const [previewLightMaps, setPreviewLightMaps] = useState<Record<string, string> | null>(null);
  const [previewLoading, setPreviewLoading] = useState(false);

  const loadReqIdRef = useRef(0);
  const previewReqIdRef = useRef(0);
  const recipeCtrl = useStudioRecipes(t);

  const setField = useCallback(
    <K extends keyof StudioControls>(key: K, value: SetStateAction<StudioControls[K]>) => {
      setControls((prev) => {
        const nextVal =
          typeof value === 'function'
            ? (value as (p: StudioControls[K]) => StudioControls[K])(prev[key])
            : value;
        return Object.is(prev[key], nextVal) ? prev : { ...prev, [key]: nextVal };
      });
    },
    [],
  );

  const captureSnapshot = useCallback(() => pickSnapshot(controls), [controls]);
  const applySnapshot = useCallback((snap: StudioSnapshot) => {
    setControls((prev) => ({ ...prev, ...snap }));
  }, []);

  const historyCtrl = useStudioHistory(captureSnapshot, applySnapshot, t);
  const { pushUndo } = historyCtrl;

  const usesRedAndBlue = (plan?.game_type ?? 0) !== GAME_TYPE_ZZMI;
  const activeRecolorList = useMemo(
    () =>
      controls.recolorLayers.length > 0
        ? controls.recolorLayers.filter((l) => l.target !== 'off' && l.strength > 0)
        : controls.recolor.target !== 'off' && controls.recolor.strength > 0
          ? [controls.recolor]
          : [],
    [controls.recolor, controls.recolorLayers],
  );
  const hasReadyRecolor = activeRecolorList.some(
    (l) => l.target !== 'custom_uv' || Boolean(l.custom_uv_seed) || controls.customUvSeed !== null,
  );
  const missingCustomUvSeed = activeRecolorList.some(
    (l) => l.target === 'custom_uv' && !l.custom_uv_seed && controls.customUvSeed === null,
  );
  const hasMaterialStudioFx =
    controls.outfitFinish !== 'off' ||
    controls.stockingSheer > 0 ||
    controls.wetFx.preset !== 'off' ||
    hasReadyRecolor;
  const isRestoreNormal =
    controls.level === 'none' &&
    controls.skinTanAmount === 0 &&
    controls.skinContourAmount === 0 &&
    !hasMaterialStudioFx &&
    !missingCustomUvSeed;

  const buildParams = useCallback(
    () => buildGlossyParams(controls, activeRecolorList),
    [activeRecolorList, controls],
  );

  const loadPreview = useCallback(
    async (syncControls = false) => {
      const reqId = ++loadReqIdRef.current;
      setLoading(true);
      try {
        const next = await commands.glossySkinPreview(gameId, folderPath);
        if (reqId !== loadReqIdRef.current) return;
        setPlan(next);
        setSelectedPaths(
          new Set(next.entries.filter((entry) => entry.recommended).map((entry) => entry.rel_path)),
        );
        const bestPreview =
          next.entries.find((e) => e.recommended && e.mask_preview_data_url) ??
          next.entries.find((e) => e.mask_preview_data_url);
        setPreviewPath((prev) =>
          prev && next.entries.some((e) => e.rel_path === prev && e.mask_preview_data_url)
            ? prev
            : (bestPreview?.rel_path ?? null),
        );
        if (syncControls) {
          if (next.active_state) {
            const mapped = controlsFromActiveState(next.active_state);
            setControls(mapped);
            if (mapped.customUvSeed) setUvTolerance(mapped.customUvSeed.tolerance);
          } else {
            setControls(defaultControlsForGame(next.game_type));
            setClusterResult(null);
            setUvPickResult(null);
          }
        }
      } catch (err) {
        if (reqId === loadReqIdRef.current) toast.error(formatAppError(err));
      } finally {
        if (reqId === loadReqIdRef.current) setLoading(false);
      }
    },
    [folderPath, gameId],
  );

  const notifyMutated = useCallback(
    async (syncControls: boolean) => {
      invalidateMod3dSceneCache(gameId, folderPath);
      window.dispatchEvent(
        new CustomEvent('emmm:glossy-skin-mutated', { detail: { gameId, folderPath } }),
      );
      onMutated?.();
      await loadPreview(syncControls);
    },
    [folderPath, gameId, loadPreview, onMutated],
  );

  useEffect(() => {
    if (!open) return;
    setAppliedSuccess(null);
    void loadPreview(true);
    return () => {
      loadReqIdRef.current += 1;
    };
  }, [open, loadPreview]);

  // Debounced UV re-pick when tolerance changes after an initial pick.
  const hasCustomUvLayer = activeRecolorList.some((l) => l.target === 'custom_uv');
  useEffect(() => {
    const seed = controls.customUvSeed;
    if (!open || !seed || !hasCustomUvLayer || !previewPath) return;
    if (Math.abs(seed.tolerance - uvTolerance) < 0.005) return;
    let cancelled = false;
    const timer = window.setTimeout(() => {
      setUvPickBusy(true);
      void commands
        .glossyPickUvCluster(gameId, folderPath, previewPath, seed.u, seed.v, uvTolerance)
        .then((res) => {
          if (cancelled) return;
          const nextSeed: CustomUvSeed = { u: res.seed_u, v: res.seed_v, tolerance: res.tolerance };
          setUvPickResult(res);
          setControls((prev) => ({
            ...prev,
            customUvSeed: nextSeed,
            recolor:
              prev.recolor.target === 'custom_uv'
                ? { ...prev.recolor, custom_uv_seed: nextSeed }
                : prev.recolor,
            recolorLayers: applyUvSeedToLayers(
              prev.recolorLayers,
              nextSeed,
              activeUvLayerIdx,
              false,
            ),
          }));
        })
        .catch((err) => {
          if (!cancelled) toast.error(formatAppError(err));
        })
        .finally(() => {
          if (!cancelled) setUvPickBusy(false);
        });
    }, 180);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [
    activeUvLayerIdx,
    controls.customUvSeed,
    folderPath,
    gameId,
    hasCustomUvLayer,
    open,
    previewPath,
    uvTolerance,
  ]);

  // Real masked LightMap, Diffuse, Auto-Face, and wet NormalMap live 3D / Before-After preview sync.
  useEffect(() => {
    const reqId = ++previewReqIdRef.current;
    if (
      !open ||
      (!show3dPreview && !showCompare) ||
      !plan?.supported ||
      isRestoreNormal ||
      selectedPaths.size === 0
    ) {
      setPreviewLightMaps(null);
      setPreviewLoading(false);
      return;
    }
    const targets = Array.from(selectedPaths);
    const params = buildParams();
    const timer = window.setTimeout(() => {
      if (reqId !== previewReqIdRef.current) return;
      setPreviewLoading(true);
      void commands
        .glossySkinPreviewLightmaps(gameId, folderPath, targets, params)
        .then((map) => {
          if (reqId !== previewReqIdRef.current) return;
          const clean: Record<string, string> = {};
          for (const [k, v] of Object.entries(map)) {
            if (typeof v === 'string') clean[k] = v;
          }
          setPreviewLightMaps(clean);
        })
        .catch((err) => {
          console.warn('glossySkinPreviewLightmaps failed:', err);
          if (reqId === previewReqIdRef.current) setPreviewLightMaps(null);
        })
        .finally(() => {
          if (reqId === previewReqIdRef.current) setPreviewLoading(false);
        });
    }, 150);

    return () => {
      previewReqIdRef.current += 1;
      window.clearTimeout(timer);
    };
  }, [
    buildParams,
    folderPath,
    gameId,
    isRestoreNormal,
    open,
    plan?.supported,
    selectedPaths,
    show3dPreview,
    showCompare,
  ]);

  const sphereStrength =
    controls.level === 'none'
      ? 0
      : isPresetLevel(controls.level)
        ? LEVEL_DEFAULTS[controls.level].sphereStrength
        : usesRedAndBlue
          ? Math.max(0.1, Math.min(1, (controls.redIntensity - 80) / 145))
          : Math.max(0.1, Math.min(1, (controls.blueSharpness - 80) / 175));

  const handleSelectPreviewPath = (relPath: string) => {
    if (relPath === previewPath) return;
    setPreviewPath(relPath);
    setClusterResult(null);
    setUvPickResult(null);
    setControls((prev) => ({ ...prev, selectedClusterIds: [], customUvSeed: null }));
  };

  const handleSelectLevel = (nextLevel: PresetLevel) => {
    pushUndo();
    const cfg = LEVEL_DEFAULTS[nextLevel];
    setControls((prev) => ({
      ...prev,
      level: nextLevel,
      redIntensity: cfg.r,
      blueSharpness: usesRedAndBlue ? cfg.gimiB : cfg.zzmiB,
    }));
  };

  const togglePath = (relPath: string) => {
    setSelectedPaths((prev) => {
      const next = new Set(prev);
      if (next.has(relPath)) next.delete(relPath);
      else next.add(relPath);
      return next;
    });
  };

  const handleDownloadFace = async (): Promise<boolean> => {
    if (downloadingFace) return false;
    setDownloadingFace(true);
    try {
      const downloaded = await commands.downloadMod3dFaceAssetsCmd(gameId, folderPath);
      if (!downloaded) {
        toast.info(t('glossy_skin.download_face_not_found'));
        return false;
      }
      toast.success(t('glossy_skin.download_face_success'));
      await notifyMutated(false);
      return true;
    } catch (err) {
      toast.error(formatAppError(err));
      return false;
    } finally {
      setDownloadingFace(false);
    }
  };

  const handleImportFace = async (dumpDir: string | null, charNameHint?: string) => {
    if (importingFace || typeof commands.importMod3dFaceFromFrameDumpCmd !== 'function') return;
    setImportingFace(true);
    const cleanName =
      (charNameHint ?? folderPath.split(/[\\/]/).pop() ?? 'Character')
        .replace(/^(DISABLED\s+|disabled\s+)/, '')
        .replace(/[^a-zA-Z0-9_-]/g, '') || 'Character';
    try {
      const res = await commands.importMod3dFaceFromFrameDumpCmd(
        gameId,
        cleanName,
        dumpDir,
        folderPath,
      );
      toast.success(
        t('preview:studio3d.import_face_success', {
          count: res.imported_files,
          character: res.character_name,
        }),
      );
      await notifyMutated(false);
    } catch (err) {
      toast.error(formatAppError(err));
    } finally {
      setImportingFace(false);
    }
  };

  const handleRevert = async (options?: { silent?: boolean }) => {
    setBusy(true);
    try {
      const result = await commands.glossySkinRevert(gameId, folderPath);
      if (result.failed > 0 && result.restored === 0) {
        toast.error(result.errors[0] ?? t('glossy_skin.revert_failed'));
      } else if (!options?.silent) {
        setAppliedSuccess({ count: result.restored, isRevert: true });
        toast.success(t('glossy_skin.revert_summary', { restored: result.restored }));
      }
      setPreviewLightMaps(null);
      setClusterResult(null);
      setUvPickResult(null);
      setControls((prev) => ({ ...prev, selectedClusterIds: [], customUvSeed: null }));
      await notifyMutated(true);
    } catch (err) {
      toast.error(formatAppError(err));
    } finally {
      setBusy(false);
    }
  };

  const handleApply = async () => {
    if (isRestoreNormal) {
      await handleRevert();
      return;
    }
    if (missingCustomUvSeed) {
      toast.info(t('glossy_skin.uv_pick_required'));
      return;
    }
    const targets = Array.from(selectedPaths);
    if (targets.length === 0) return;
    setBusy(true);
    try {
      const result = await commands.glossySkinApply(gameId, folderPath, targets, buildParams());
      if (result.failed > 0 && result.applied === 0) {
        toast.error(result.errors[0] ?? t('glossy_skin.apply_failed'));
      } else {
        setAppliedSuccess({ count: result.applied, isRevert: false });
        toast.success(
          t('glossy_skin.apply_summary', {
            applied: result.applied,
            skipped: result.skipped,
            failed: result.failed,
          }),
        );
      }
      setPreviewLightMaps(null);
      await notifyMutated(false);
    } catch (err) {
      toast.error(formatAppError(err));
    } finally {
      setBusy(false);
    }
  };

  const runClusterDetect = async (kOverride?: number, idsOverride?: number[]) => {
    const targetRel =
      previewPath ??
      plan?.entries.find((e) => e.recommended)?.rel_path ??
      plan?.entries[0]?.rel_path;
    if (!targetRel || clusterBusy) return;
    const nextIds = idsOverride ?? controls.selectedClusterIds;
    setClusterBusy(true);
    try {
      const res = await commands.glossyDetectMaterialClusters(
        gameId,
        folderPath,
        targetRel,
        kOverride ?? controls.clusterK,
        nextIds.length > 0 ? nextIds : null,
      );
      setClusterResult(res);
    } catch (err) {
      toast.error(formatAppError(err));
    } finally {
      setClusterBusy(false);
    }
  };

  const handleChangeClusterK = (nextK: number) => {
    setControls((prev) => ({ ...prev, clusterK: nextK, selectedClusterIds: [] }));
    if (clusterResult) void runClusterDetect(nextK, []);
  };

  const handleToggleCluster = (cluster: MaterialClusterInfo) => {
    const exists = controls.selectedClusterIds.includes(cluster.id);
    const nextIds = exists
      ? controls.selectedClusterIds.filter((id) => id !== cluster.id)
      : [...controls.selectedClusterIds, cluster.id];
    setControls((prev) => {
      if (exists) return { ...prev, selectedClusterIds: nextIds };
      if (cluster.label === 'metallic') {
        return { ...prev, selectedClusterIds: nextIds, outfitFinish: 'metallic' };
      }
      if (cluster.label !== 'hair' && cluster.label !== 'cloth') {
        return { ...prev, selectedClusterIds: nextIds };
      }
      const target = cluster.label === 'hair' ? 'hair' : 'outfit';
      const defaultLayer: RecolorParams =
        target === 'hair'
          ? { target: 'hair', preset: 'blue', target_hex: '#3b82f6', strength: 85 }
          : { target: 'outfit', preset: 'black', target_hex: '#1e1b22', strength: 85 };
      return {
        ...prev,
        selectedClusterIds: nextIds,
        recolor: { ...prev.recolor, target },
        recolorLayers: prev.recolorLayers.some((l) => l.target === target)
          ? prev.recolorLayers
          : [...prev.recolorLayers.filter((l) => l.target !== 'off'), defaultLayer],
      };
    });
    void runClusterDetect(controls.clusterK, nextIds);
  };

  const handleResetTab = (tab: StudioTab) => {
    pushUndo();
    if (tab === 'skin') {
      setControls((prev) => ({
        ...prev,
        level: 'none',
        finish: 'smooth',
        skinTanAmount: 0,
        skinContourAmount: 0,
        skinTanUndertone: 'warm',
        preserveBlush: true,
        subtleFaceGloss: false,
      }));
      return;
    }
    if (tab === 'wet_cloth') {
      setControls((prev) => ({
        ...prev,
        wetFx: DEFAULT_WET_FX,
        outfitFinish: 'off',
        stockingTintHex: DEFAULT_STOCKING_TINT_HEX,
        stockingSheer: 0,
        selectedClusterIds: [],
      }));
      setClusterResult(null);
      return;
    }
    setControls((prev) => ({
      ...prev,
      recolor: DEFAULT_RECOLOR,
      recolorLayers: [],
      customUvSeed: null,
    }));
    setUvPickResult(null);
  };

  const autoSelectHairEntries = useCallback(() => {
    if (!plan) return;
    const hairEntries = plan.entries.filter((e) => isHairEntryPath(e.rel_path));
    if (hairEntries.length === 0) return;
    setSelectedPaths((prev) => {
      const next = new Set(prev);
      for (const e of hairEntries) next.add(e.rel_path);
      return next;
    });
    const firstPreview = hairEntries.find((e) => e.mask_preview_data_url);
    if (firstPreview) setPreviewPath(firstPreview.rel_path);
  }, [plan]);

  const handleChangeRecolor = useCallback(
    (updater: (prev: RecolorParams) => RecolorParams) => {
      setControls((prev) => {
        const next = updater(prev.recolor);
        if (next.target === 'hair' && prev.recolor.target !== 'hair') autoSelectHairEntries();
        return { ...prev, recolor: next };
      });
    },
    [autoSelectHairEntries],
  );

  const handleChangeRecolorLayers = useCallback(
    (next: RecolorParams[]) => {
      setField('recolorLayers', next);
      if (next.some((l) => l.target === 'hair' && l.strength > 0)) autoSelectHairEntries();
    },
    [autoSelectHairEntries, setField],
  );

  const applyGlossyParams = useCallback(
    (p: GlossySkinParams) => {
      pushUndo();
      setControls((prev) => controlsFromParams(prev, p));
    },
    [pushUndo],
  );

  const handleApplyRecipe = (recipe: StudioRecipePreset) => {
    pushUndo();
    const next = controlsFromRecipe(controls, recipe, usesRedAndBlue);
    setControls(next);
    if (next.recolorLayers.some((l) => l.target === 'hair')) autoSelectHairEntries();
    toast.success(t('glossy_skin.recipe_applied', { name: recipe.name }));
  };

  const handleSaveRecipe = (name: string, bodyShapeExtra?: StudioRecipePreset['bodyShape']) => {
    recipeCtrl.handleSaveRecipe(name, {
      level: controls.level,
      finish: controls.finish,
      skinTanAmount: controls.skinTanAmount,
      skinContourAmount: controls.skinContourAmount,
      skinTanUndertone: controls.skinTanUndertone,
      outfitFinish: controls.outfitFinish,
      stockingTintHex: controls.stockingTintHex,
      stockingSheer: controls.stockingSheer,
      wetFx: controls.wetFx,
      recolor: activeRecolorList[0] ?? controls.recolor,
      ...(activeRecolorList.length > 0 ? { recolorLayers: activeRecolorList } : {}),
      ...(bodyShapeExtra ? { bodyShape: bodyShapeExtra } : {}),
    });
  };

  const handlePickUvCoords = useCallback(
    async (targetRel: string, uRaw: number, vRaw: number) => {
      if (!targetRel || uvPickBusy) return;
      setPreviewPath(targetRel);
      setUvPickBusy(true);
      try {
        const res = await commands.glossyPickUvCluster(
          gameId,
          folderPath,
          targetRel,
          Math.max(0, Math.min(1, uRaw)),
          Math.max(0, Math.min(1, vRaw)),
          uvTolerance,
        );
        const nextSeed: CustomUvSeed = { u: res.seed_u, v: res.seed_v, tolerance: res.tolerance };
        setUvPickResult(res);
        setControls((prev) => ({
          ...prev,
          customUvSeed: nextSeed,
          recolor: { ...prev.recolor, target: 'custom_uv', custom_uv_seed: nextSeed },
          recolorLayers: applyUvSeedToLayers(prev.recolorLayers, nextSeed, activeUvLayerIdx, true),
        }));
      } catch (err) {
        toast.error(formatAppError(err));
      } finally {
        setUvPickBusy(false);
      }
    },
    [activeUvLayerIdx, folderPath, gameId, uvPickBusy, uvTolerance],
  );

  const handlePickUv = async (event: React.MouseEvent<HTMLImageElement>) => {
    const targetRel = previewPath ?? plan?.entries[0]?.rel_path;
    if (!targetRel) return;
    const rect = event.currentTarget.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return;
    await handlePickUvCoords(
      targetRel,
      (event.clientX - rect.left) / rect.width,
      (event.clientY - rect.top) / rect.height,
    );
  };

  return {
    plan,
    loading,
    busy,
    appliedSuccess,
    setAppliedSuccess,
    downloadingFace,
    importingFace,
    selectedPaths,
    previewPath,
    ...controls,
    setLevel: (v: SetStateAction<GlossyPreset>) => setField('level', v),
    setFinish: (v: SetStateAction<GlossyFinish>) => setField('finish', v),
    setSkinTanAmount: (v: SetStateAction<number>) => setField('skinTanAmount', v),
    setSkinContourAmount: (v: SetStateAction<number>) => setField('skinContourAmount', v),
    setSkinTanUndertone: (v: SetStateAction<SkinTanUndertone>) => setField('skinTanUndertone', v),
    setAutoSyncFace: (v: SetStateAction<boolean>) => setField('autoSyncFace', v),
    setPreserveBlush: (v: SetStateAction<boolean>) => setField('preserveBlush', v),
    setSubtleFaceGloss: (v: SetStateAction<boolean>) => setField('subtleFaceGloss', v),
    setScope: (v: SetStateAction<GlossyScope>) => setField('scope', v),
    setBlackEdgeSuppression: (v: SetStateAction<BlackEdgeSuppression>) =>
      setField('blackEdgeSuppression', v),
    setOutfitFinish: (v: SetStateAction<OutfitFinishPreset>) => setField('outfitFinish', v),
    setStockingTintHex: (v: SetStateAction<string>) => setField('stockingTintHex', v),
    setStockingSheer: (v: SetStateAction<number>) => setField('stockingSheer', v),
    setVariantMode: (v: SetStateAction<boolean>) => setField('variantMode', v),
    setVariantHotkey: (v: SetStateAction<string>) => setField('variantHotkey', v),
    setWetFx: (v: SetStateAction<WetFxParams>) => setField('wetFx', v),
    setRecolor: (v: SetStateAction<RecolorParams>) => setField('recolor', v),
    activeTab,
    setActiveTab,
    handleChangeRecolorLayers,
    handleChangeRecolor,
    buildParams,
    applyGlossyParams,
    uvTolerance,
    setUvTolerance,
    clusterResult,
    clusterBusy,
    recipes: recipeCtrl.recipes,
    uvPickResult,
    uvPickBusy,
    activeUvLayerIdx,
    setActiveUvLayerIdx,
    show3dPreview,
    setShow3dPreview,
    showCompare,
    setShowCompare,
    previewLightMaps,
    previewLoading,
    hasMaterialStudioFx,
    missingCustomUvSeed,
    isRestoreNormal,
    sphereStrength,
    handleSelectPreviewPath,
    handleSelectLevel,
    togglePath,
    handleDownloadFace,
    handleImportFace,
    handleRevert,
    handleApply,
    handleDetectClusters: () => runClusterDetect(controls.clusterK, controls.selectedClusterIds),
    handleChangeClusterK,
    handleToggleCluster,
    handleClearClusters: () => {
      setField('selectedClusterIds', []);
      void runClusterDetect(controls.clusterK, []);
    },
    handleResetTab,
    handleApplyRecipe,
    handleSaveRecipe,
    handleDeleteRecipe: recipeCtrl.handleDeleteRecipe,
    handleExportRecipes: recipeCtrl.handleExportRecipes,
    handleImportRecipes: recipeCtrl.handleImportRecipes,
    canUndo: historyCtrl.canUndo,
    canRedo: historyCtrl.canRedo,
    handleUndo: historyCtrl.handleUndo,
    handleRedo: historyCtrl.handleRedo,
    snapshotA: historyCtrl.snapshotA,
    snapshotB: historyCtrl.snapshotB,
    activeSlot: historyCtrl.activeSlot,
    handleSaveSlot: historyCtrl.handleSaveSlot,
    handleLoadSlot: historyCtrl.handleLoadSlot,
    handlePickUv,
    handlePickUvCoords,
  };
}
