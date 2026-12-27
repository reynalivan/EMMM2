import {
  type SetStateAction,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from 'react';
import { invalidateMod3dSceneCache } from '@/features/mod-3d-viewer/@x/mod-studio';
import { commands } from '@/shared/api/tauri/bindings';
import type {
  BlackEdgeSuppression,
  CustomUvSeed,
  GlossyPreset,
  GlossyPreviewPlan,
  GlossyScope,
  GlossySkinParams,
  MaterialClusterInfo,
  MaterialSegmentResult,
  OutfitFinishPreset,
  RecolorParams,
  SkinHighlightTone,
  SkinTanUndertone,
  StockingTargetMode,
  UvPickResult,
  WetFxParams,
} from '@/shared/api/tauri/bindings.gen';
import { formatAppError } from '@/shared/lib/appError';
import { toast } from '@/shared/ui/toast';
import type { StudioRecipePreset } from '../components/presetStorage';
import {
  DEFAULT_RECOLOR,
  DEFAULT_STOCKING_TINT_HEX,
  DEFAULT_WET_FX,
  GAME_TYPE_ZZMI,
  LEVEL_DEFAULTS,
  type GlossyFinish,
  type PresetLevel,
  type StudioTab,
} from '../components/studioConstants';
import {
  applyUvSeedToLayers,
  buildGlossyParams,
  computeSphereStrength,
  controlsFromActiveState,
  controlsFromParams,
  controlsFromRecipe,
  DEFAULT_CONTROLS,
  defaultControlsForGame,
  firstCustomUvSeed,
  pickSnapshot,
  type StudioControls,
  type StudioSnapshot,
} from '../lib/studioControlMappers';
import { getActiveRecolorLayers, isHairEntryPath } from '../lib/studioDomain';
import { useStudioRecipes } from './useStudioRecipes';

export type { StudioSnapshot };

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
  const [extractingHairPalette, setExtractingHairPalette] = useState(false);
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
  const uvPickReqIdRef = useRef(0);
  const uvSeedSourceRelByLayerRef = useRef<Map<number, string>>(new Map());
  const controlsRef = useRef(controls);
  const planRef = useRef(plan);
  const selectedPathsRef = useRef(selectedPaths);
  const previewPathRef = useRef(previewPath);
  useLayoutEffect(() => {
    controlsRef.current = controls;
    planRef.current = plan;
    selectedPathsRef.current = selectedPaths;
    previewPathRef.current = previewPath;
  }, [controls, plan, previewPath, selectedPaths]);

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

  const setters = useMemo(
    () => ({
      setLevel: (v: SetStateAction<GlossyPreset>) => setField('level', v),
      setFinish: (v: SetStateAction<GlossyFinish>) => setField('finish', v),
      setSkinTanAmount: (v: SetStateAction<number>) => setField('skinTanAmount', v),
      setSkinContourAmount: (v: SetStateAction<number>) => setField('skinContourAmount', v),
      setSkinHighlightIntensity: (v: SetStateAction<number | null>) =>
        setField('skinHighlightIntensity', v),
      setSkinHighlightTone: (v: SetStateAction<SkinHighlightTone>) =>
        setField('skinHighlightTone', v),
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
      setStockingTarget: (v: SetStateAction<StockingTargetMode>) => setField('stockingTarget', v),
      setVariantMode: (v: SetStateAction<boolean>) => setField('variantMode', v),
      setVariantHotkey: (v: SetStateAction<string>) => setField('variantHotkey', v),
      setWetFx: (v: SetStateAction<WetFxParams>) => setField('wetFx', v),
      setRecolor: (v: SetStateAction<RecolorParams>) => setField('recolor', v),
    }),
    [setField],
  );

  const getSnapshot = useCallback(() => pickSnapshot(controlsRef.current), []);
  const applySnapshot = useCallback((snap: StudioSnapshot) => {
    setControls((prev) => ({ ...prev, ...snap }));
  }, []);

  const usesRedAndBlue = (plan?.game_type ?? 0) !== GAME_TYPE_ZZMI;
  const activeRecolorList = useMemo(
    () => getActiveRecolorLayers(controls.recolorLayers, controls.recolor),
    [controls.recolor, controls.recolorLayers],
  );
  const uvLayers = useMemo(
    () => activeRecolorList.filter((l) => l.target === 'custom_uv'),
    [activeRecolorList],
  );
  const activeUvSeed =
    uvLayers[Math.max(0, Math.min(activeUvLayerIdx, Math.max(0, uvLayers.length - 1)))]
      ?.custom_uv_seed ?? null;

  const hasReadyRecolor = activeRecolorList.some(
    (l) => l.target !== 'custom_uv' || Boolean(l.custom_uv_seed),
  );
  const missingCustomUvSeed = activeRecolorList.some(
    (l) => l.target === 'custom_uv' && !l.custom_uv_seed,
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
    (controls.skinHighlightIntensity ?? 0) === 0 &&
    !hasMaterialStudioFx &&
    !missingCustomUvSeed;

  const buildParams = useCallback(() => {
    const c = controlsRef.current;
    return buildGlossyParams(c, getActiveRecolorLayers(c.recolorLayers, c.recolor));
  }, []);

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
            const initialSeed = firstCustomUvSeed(mapped.recolorLayers) ?? mapped.customUvSeed;
            if (initialSeed) setUvTolerance(initialSeed.tolerance);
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

  const reloadPreview = useCallback(() => loadPreview(false), [loadPreview]);

  const emitMutated = useCallback(() => {
    invalidateMod3dSceneCache(gameId, folderPath);
    if (onMutated) {
      onMutated();
    } else {
      window.dispatchEvent(
        new CustomEvent('emmm:glossy-skin-mutated', { detail: { gameId, folderPath } }),
      );
    }
  }, [folderPath, gameId, onMutated]);

  const notifyMutated = useCallback(
    async (syncControls: boolean, suppressNotify = false) => {
      invalidateMod3dSceneCache(gameId, folderPath);
      if (!suppressNotify) {
        emitMutated();
      }
      await loadPreview(syncControls);
    },
    [emitMutated, folderPath, gameId, loadPreview],
  );

  useEffect(() => {
    if (!open) return;
    setAppliedSuccess(null);
    void loadPreview(true);
    return () => {
      loadReqIdRef.current += 1;
    };
  }, [open, loadPreview]);

  const handleSelectUvLayerIdx = useCallback(
    (nextIdx: number) => {
      setActiveUvLayerIdx(nextIdx);
      const targetSeed = uvLayers[nextIdx]?.custom_uv_seed;
      if (targetSeed) {
        setUvTolerance(targetSeed.tolerance);
      }
    },
    [uvLayers],
  );

  // Debounced UV re-pick when tolerance changes on the currently active Custom UV layer.
  useEffect(() => {
    const targetRel = uvSeedSourceRelByLayerRef.current.get(activeUvLayerIdx) ?? previewPath;
    if (!open || !activeUvSeed || !targetRel) return;
    if (Math.abs(activeUvSeed.tolerance - uvTolerance) < 0.005) return;
    let cancelled = false;
    const targetLayerIdx = activeUvLayerIdx;
    const timer = window.setTimeout(() => {
      if (cancelled) return;
      const reqId = ++uvPickReqIdRef.current;
      setUvPickBusy(true);
      void commands
        .glossyPickUvCluster(
          gameId,
          folderPath,
          targetRel,
          activeUvSeed.u,
          activeUvSeed.v,
          uvTolerance,
        )
        .then((res) => {
          if (cancelled || reqId !== uvPickReqIdRef.current) return;
          const nextSeed: CustomUvSeed = { u: res.seed_u, v: res.seed_v, tolerance: res.tolerance };
          setUvPickResult(res);
          setControls((prev) => {
            const nextLayers = applyUvSeedToLayers(
              prev.recolorLayers,
              nextSeed,
              targetLayerIdx,
              false,
            );
            return {
              ...prev,
              customUvSeed: firstCustomUvSeed(nextLayers) ?? nextSeed,
              recolor:
                nextLayers[0] ??
                (prev.recolor.target === 'custom_uv'
                  ? { ...prev.recolor, custom_uv_seed: nextSeed }
                  : prev.recolor),
              recolorLayers: nextLayers,
            };
          });
        })
        .catch((err) => {
          if (!cancelled && reqId === uvPickReqIdRef.current) toast.error(formatAppError(err));
        })
        .finally(() => {
          if (reqId === uvPickReqIdRef.current) setUvPickBusy(false);
        });
    }, 180);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [activeUvLayerIdx, activeUvSeed, folderPath, gameId, open, previewPath, uvTolerance]);

  // Real masked LightMap, Diffuse, Auto-Face, and wet NormalMap live 3D / Before-After preview sync.
  const livePreviewParams = useMemo(
    () => buildGlossyParams(controls, activeRecolorList),
    [activeRecolorList, controls],
  );

  useEffect(() => {
    const reqId = ++previewReqIdRef.current;
    if (
      !open ||
      (!show3dPreview && !showCompare) ||
      !plan?.supported ||
      (isRestoreNormal && !plan.has_any_backup) ||
      selectedPaths.size === 0
    ) {
      setPreviewLightMaps(null);
      setPreviewLoading(false);
      return;
    }
    const targets = Array.from(selectedPaths);
    const timer = window.setTimeout(() => {
      if (reqId !== previewReqIdRef.current) return;
      setPreviewLoading(true);
      void commands
        .glossySkinPreviewLightmaps(gameId, folderPath, targets, livePreviewParams)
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
    folderPath,
    gameId,
    isRestoreNormal,
    livePreviewParams,
    open,
    plan?.supported,
    selectedPaths,
    show3dPreview,
    showCompare,
  ]);

  const sphereStrength = computeSphereStrength(controls, usesRedAndBlue);

  const handleSelectPreviewPath = useCallback((relPath: string) => {
    if (relPath === previewPathRef.current) return;
    setPreviewPath(relPath);
    setClusterResult(null);
    setUvPickResult(null);
    setControls((prev) => ({ ...prev, selectedClusterIds: [] }));
  }, []);

  const handleSelectLevel = useCallback(
    (nextLevel: PresetLevel) => {
      const cfg = LEVEL_DEFAULTS[nextLevel];
      setControls((prev) => ({
        ...prev,
        level: nextLevel,
        redIntensity: cfg.r,
        blueSharpness: usesRedAndBlue ? cfg.gimiB : cfg.zzmiB,
      }));
    },
    [usesRedAndBlue],
  );

  const togglePath = useCallback((relPath: string) => {
    setSelectedPaths((prev) => {
      const next = new Set(prev);
      if (next.has(relPath)) next.delete(relPath);
      else next.add(relPath);
      return next;
    });
  }, []);

  const handleDownloadFace = useCallback(async (): Promise<boolean> => {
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
  }, [downloadingFace, folderPath, gameId, notifyMutated, t]);

  const handleImportFace = useCallback(
    async (dumpDir: string | null, charNameHint?: string) => {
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
    },
    [folderPath, gameId, importingFace, notifyMutated, t],
  );

  const handleRevert = useCallback(
    async (options?: { silent?: boolean; suppressNotify?: boolean }): Promise<boolean> => {
      setBusy(true);
      try {
        const result = await commands.glossySkinRevert(gameId, folderPath);
        if (result.failed > 0 && result.restored === 0) {
          toast.error(result.errors[0] ?? t('glossy_skin.revert_failed'));
          return false;
        }
        if (!options?.silent) {
          setAppliedSuccess({ count: result.restored, isRevert: true });
          toast.success(t('glossy_skin.revert_summary', { restored: result.restored }));
        }
        setPreviewLightMaps(null);
        setClusterResult(null);
        setUvPickResult(null);
        setControls((prev) => ({ ...prev, selectedClusterIds: [], customUvSeed: null }));
        await notifyMutated(true, options?.suppressNotify);
        return true;
      } catch (err) {
        toast.error(formatAppError(err));
        return false;
      } finally {
        setBusy(false);
      }
    },
    [folderPath, gameId, notifyMutated, t],
  );

  const handleApply = useCallback(
    async (options?: { suppressNotify?: boolean }): Promise<boolean> => {
      if (isRestoreNormal) {
        return handleRevert(options);
      }
      if (missingCustomUvSeed) {
        toast.info(t('glossy_skin.uv_pick_required'));
        return false;
      }
      const targets = Array.from(selectedPathsRef.current);
      if (targets.length === 0) return false;
      setBusy(true);
      try {
        const result = await commands.glossySkinApply(gameId, folderPath, targets, buildParams());
        if (result.failed > 0 && result.applied === 0) {
          toast.error(result.errors[0] ?? t('glossy_skin.apply_failed'));
          return false;
        }
        setAppliedSuccess({ count: result.applied, isRevert: false });
        toast.success(
          t('glossy_skin.apply_summary', {
            applied: result.applied,
            skipped: result.skipped,
            failed: result.failed,
          }),
        );
        setPreviewLightMaps(null);
        await notifyMutated(false, options?.suppressNotify);
        return true;
      } catch (err) {
        toast.error(formatAppError(err));
        return false;
      } finally {
        setBusy(false);
      }
    },
    [
      buildParams,
      folderPath,
      gameId,
      handleRevert,
      isRestoreNormal,
      missingCustomUvSeed,
      notifyMutated,
      t,
    ],
  );

  const runClusterDetect = useCallback(
    async (kOverride?: number, idsOverride?: number[]) => {
      const currentPlan = planRef.current;
      const targetRel =
        previewPathRef.current ??
        currentPlan?.entries.find((e) => e.recommended)?.rel_path ??
        currentPlan?.entries[0]?.rel_path;
      if (!targetRel || clusterBusy) return;
      const nextIds = idsOverride ?? controlsRef.current.selectedClusterIds;
      setClusterBusy(true);
      try {
        const res = await commands.glossyDetectMaterialClusters(
          gameId,
          folderPath,
          targetRel,
          kOverride ?? controlsRef.current.clusterK,
          nextIds.length > 0 ? nextIds : null,
        );
        setClusterResult(res);
      } catch (err) {
        toast.error(formatAppError(err));
      } finally {
        setClusterBusy(false);
      }
    },
    [clusterBusy, folderPath, gameId],
  );

  const handleChangeClusterK = useCallback(
    (nextK: number) => {
      setControls((prev) => ({ ...prev, clusterK: nextK, selectedClusterIds: [] }));
      if (clusterResult) void runClusterDetect(nextK, []);
    },
    [clusterResult, runClusterDetect],
  );

  const handleToggleCluster = useCallback(
    (cluster: MaterialClusterInfo) => {
      const curIds = controlsRef.current.selectedClusterIds;
      const exists = curIds.includes(cluster.id);
      const nextIds = exists ? curIds.filter((id) => id !== cluster.id) : [...curIds, cluster.id];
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
        const nextLayers = prev.recolorLayers.some((l) => l.target === target)
          ? prev.recolorLayers
          : [...prev.recolorLayers.filter((l) => l.target !== 'off'), defaultLayer];
        return {
          ...prev,
          selectedClusterIds: nextIds,
          recolor: nextLayers[0] ?? defaultLayer,
          recolorLayers: nextLayers,
        };
      });
      void runClusterDetect(controlsRef.current.clusterK, nextIds);
    },
    [runClusterDetect],
  );

  const handleClearClusters = useCallback(() => {
    setField('selectedClusterIds', []);
    void runClusterDetect(controlsRef.current.clusterK, []);
  }, [runClusterDetect, setField]);

  const handleDetectClusters = useCallback(() => {
    void runClusterDetect(controlsRef.current.clusterK, controlsRef.current.selectedClusterIds);
  }, [runClusterDetect]);

  const handleResetTab = useCallback((tab: StudioTab) => {
    if (tab === 'skin') {
      setControls((prev) => ({
        ...prev,
        level: 'none',
        finish: 'smooth',
        skinTanAmount: 0,
        skinContourAmount: 0,
        skinHighlightIntensity: null,
        skinHighlightTone: 'auto',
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
        stockingTarget: 'auto',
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
    setActiveUvLayerIdx(0);
  }, []);

  const autoSelectHairEntries = useCallback(() => {
    const currentPlan = planRef.current;
    if (!currentPlan) return;
    const hairEntries = currentPlan.entries.filter((e) =>
      isHairEntryPath(e.rel_path, currentPlan.game_type),
    );
    if (hairEntries.length === 0) return;
    setSelectedPaths((prev) => {
      const next = new Set(prev);
      for (const e of hairEntries) next.add(e.rel_path);
      return next;
    });
    const firstPreview = hairEntries.find((e) => e.mask_preview_data_url);
    if (firstPreview) setPreviewPath(firstPreview.rel_path);
  }, []);

  const handleChangeRecolorLayers = useCallback(
    (next: RecolorParams[]) => {
      setControls((prev) => ({
        ...prev,
        recolorLayers: next,
        recolor: next[0] ?? DEFAULT_RECOLOR,
        customUvSeed: firstCustomUvSeed(next),
      }));
      if (next.some((l) => l.target === 'hair' && l.strength > 0)) autoSelectHairEntries();
    },
    [autoSelectHairEntries],
  );

  const handleExtractHairPalette = useCallback(
    async (imagePath: string, onBeforeApply?: () => void): Promise<boolean> => {
      if (extractingHairPalette || !imagePath.trim()) return false;
      setExtractingHairPalette(true);
      try {
        const res = await commands.glossyExtractHairPalette(imagePath);
        onBeforeApply?.();
        autoSelectHairEntries();
        setControls((prev) => {
          const base = getActiveRecolorLayers(prev.recolorLayers, prev.recolor);
          const existingHair = base.find((l) => l.target === 'hair');
          const nextHair: RecolorParams = {
            target: 'hair',
            preset: 'custom',
            target_hex: res.base_hex,
            strength: existingHair?.strength ?? 90,
            custom_uv_seed: null,
            preserve_metallic: existingHair?.preserve_metallic ?? true,
            exclude_mode: false,
            shadow_hex: res.shadow_hex,
            highlight_hex: res.highlight_hex,
            tip_hex: res.tip_hex,
            gradient_start: existingHair?.gradient_start ?? 52,
            gradient_fade: existingHair?.gradient_fade ?? 35,
            gradient_mix: res.suggested_gradient_mix,
            hair_sheen:
              existingHair?.hair_sheen && existingHair.hair_sheen !== 'off'
                ? existingHair.hair_sheen
                : 'silk',
            strand_contrast: res.suggested_contrast,
            exclude_hair_accessories: existingHair?.exclude_hair_accessories ?? true,
          };
          const updated = [
            ...base.filter((l) => l.target !== 'hair' && l.target !== 'off'),
            nextHair,
          ];
          return {
            ...prev,
            recolor: updated[0] ?? nextHair,
            recolorLayers: updated,
          };
        });
        toast.success(t('glossy_skin.recolor_hair_matched', { base: res.base_hex }));
        return true;
      } catch (err) {
        toast.error(formatAppError(err));
        return false;
      } finally {
        setExtractingHairPalette(false);
      }
    },
    [autoSelectHairEntries, extractingHairPalette, t],
  );

  const applyGlossyParams = useCallback((p: GlossySkinParams) => {
    setControls((prev) => controlsFromParams(prev, p));
    const seed =
      firstCustomUvSeed(getActiveRecolorLayers(p.recolor_layers, p.recolor)) ?? p.custom_uv_seed;
    if (seed) setUvTolerance(seed.tolerance);
  }, []);

  const handleApplyRecipe = useCallback(
    (recipe: StudioRecipePreset) => {
      const next = controlsFromRecipe(controlsRef.current, recipe, usesRedAndBlue);
      setControls(next);
      if (next.recolorLayers.some((l) => l.target === 'hair')) autoSelectHairEntries();
      toast.success(t('glossy_skin.recipe_applied', { name: recipe.name }));
    },
    [autoSelectHairEntries, t, usesRedAndBlue],
  );

  const handleSaveRecipe = useCallback(
    (name: string, bodyShapeExtra?: StudioRecipePreset['bodyShape']) => {
      const c = controlsRef.current;
      const activeLayers = getActiveRecolorLayers(c.recolorLayers, c.recolor);
      recipeCtrl.handleSaveRecipe(name, {
        level: c.level,
        finish: c.finish,
        redIntensity: c.redIntensity,
        blueSharpness: c.blueSharpness,
        skinTanAmount: c.skinTanAmount,
        skinContourAmount: c.skinContourAmount,
        skinHighlightIntensity: c.skinHighlightIntensity,
        skinHighlightTone: c.skinHighlightTone,
        skinTanUndertone: c.skinTanUndertone,
        outfitFinish: c.outfitFinish,
        stockingTintHex: c.stockingTintHex,
        stockingSheer: c.stockingSheer,
        stockingTarget: c.stockingTarget,
        wetFx: c.wetFx,
        recolor: activeLayers[0] ?? c.recolor,
        ...(activeLayers.length > 0 ? { recolorLayers: activeLayers } : {}),
        ...(bodyShapeExtra ? { bodyShape: bodyShapeExtra } : {}),
      });
    },
    [recipeCtrl],
  );

  const handlePickUvCoords = useCallback(
    async (targetRel: string, uRaw: number, vRaw: number, uvLayerIdxOverride?: number) => {
      if (!targetRel) return;
      const reqId = ++uvPickReqIdRef.current;
      const effectiveLayerIdx = uvLayerIdxOverride ?? activeUvLayerIdx;
      uvSeedSourceRelByLayerRef.current.set(effectiveLayerIdx, targetRel);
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
        if (reqId !== uvPickReqIdRef.current) return;
        const nextSeed: CustomUvSeed = { u: res.seed_u, v: res.seed_v, tolerance: res.tolerance };
        setUvPickResult(res);
        setControls((prev) => {
          const nextLayers = applyUvSeedToLayers(
            prev.recolorLayers,
            nextSeed,
            effectiveLayerIdx,
            true,
          );
          return {
            ...prev,
            customUvSeed: nextSeed,
            recolor: nextLayers[0] ?? {
              ...prev.recolor,
              target: 'custom_uv',
              custom_uv_seed: nextSeed,
            },
            recolorLayers: nextLayers,
          };
        });
      } catch (err) {
        if (reqId === uvPickReqIdRef.current) toast.error(formatAppError(err));
      } finally {
        if (reqId === uvPickReqIdRef.current) setUvPickBusy(false);
      }
    },
    [activeUvLayerIdx, folderPath, gameId, uvTolerance],
  );

  const handlePickUv = useCallback(
    async (event: React.MouseEvent<HTMLImageElement>) => {
      const targetRel = previewPathRef.current ?? planRef.current?.entries[0]?.rel_path;
      if (!targetRel) return;
      const rect = event.currentTarget.getBoundingClientRect();
      if (rect.width <= 0 || rect.height <= 0) return;
      await handlePickUvCoords(
        targetRel,
        (event.clientX - rect.left) / rect.width,
        (event.clientY - rect.top) / rect.height,
      );
    },
    [handlePickUvCoords],
  );

  return {
    plan,
    loading,
    busy,
    appliedSuccess,
    setAppliedSuccess,
    downloadingFace,
    importingFace,
    extractingHairPalette,
    selectedPaths,
    setSelectedPaths,
    previewPath,
    ...controls,
    ...setters,
    getSnapshot,
    applySnapshot,
    activeTab,
    setActiveTab,
    handleChangeRecolorLayers,
    buildParams,
    applyGlossyParams,
    reloadPreview,
    emitMutated,
    uvTolerance,
    setUvTolerance,
    clusterResult,
    clusterBusy,
    recipes: recipeCtrl.recipes,
    uvPickResult,
    uvPickBusy,
    activeUvLayerIdx,
    setActiveUvLayerIdx: handleSelectUvLayerIdx,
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
    handleExtractHairPalette,
    handleRevert,
    handleApply,
    handleDetectClusters,
    handleChangeClusterK,
    handleToggleCluster,
    handleClearClusters,
    handleResetTab,
    handleApplyRecipe,
    handleSaveRecipe,
    handleDeleteRecipe: recipeCtrl.handleDeleteRecipe,
    handleExportRecipes: recipeCtrl.handleExportRecipes,
    handleImportRecipes: recipeCtrl.handleImportRecipes,
    handlePickUv,
    handlePickUvCoords,
  };
}
