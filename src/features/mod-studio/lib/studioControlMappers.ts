import type {
  BlackEdgeSuppression,
  CustomUvSeed,
  GlossyActiveState,
  GlossyPreset,
  GlossyScope,
  GlossySkinParams,
  OutfitFinishPreset,
  RecolorParams,
  SkinHighlightTone,
  SkinTanUndertone,
  StockingTargetMode,
  WetFxParams,
} from '@/shared/api/tauri/bindings.gen';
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
} from '../components/studioConstants';
import { getActiveRecolorLayers, normalizeOutfit } from './studioDomain';

export interface StudioSnapshot {
  level: GlossyPreset;
  finish: GlossyFinish;
  redIntensity: number;
  blueSharpness: number;
  skinTanAmount: number;
  skinContourAmount: number;
  skinHighlightIntensity: number | null;
  skinHighlightTone: SkinHighlightTone;
  skinTanUndertone: SkinTanUndertone;
  autoSyncFace: boolean;
  preserveBlush: boolean;
  subtleFaceGloss: boolean;
  scope: GlossyScope;
  blackEdgeSuppression: BlackEdgeSuppression;
  outfitFinish: OutfitFinishPreset;
  stockingTintHex: string;
  stockingSheer: number;
  stockingTarget: StockingTargetMode;
  wetFx: WetFxParams;
  recolor: RecolorParams;
  recolorLayers: RecolorParams[];
  clusterK: number;
  selectedClusterIds: number[];
  customUvSeed: CustomUvSeed | null;
  variantMode: boolean;
  variantHotkey: string;
}

export type StudioControls = StudioSnapshot;

export const DEFAULT_CONTROLS: StudioControls = {
  level: 'level_3',
  finish: 'smooth',
  redIntensity: 190,
  blueSharpness: 90,
  skinTanAmount: 0,
  skinContourAmount: 0,
  skinHighlightIntensity: null,
  skinHighlightTone: 'auto',
  skinTanUndertone: 'warm',
  autoSyncFace: true,
  preserveBlush: true,
  subtleFaceGloss: false,
  scope: 'auto_skin',
  blackEdgeSuppression: 'auto_high',
  outfitFinish: 'off',
  stockingTintHex: DEFAULT_STOCKING_TINT_HEX,
  stockingSheer: 0,
  stockingTarget: 'auto',
  variantMode: false,
  variantHotkey: DEFAULT_VARIANT_HOTKEY,
  wetFx: DEFAULT_WET_FX,
  recolor: DEFAULT_RECOLOR,
  recolorLayers: [],
  customUvSeed: null,
  clusterK: 4,
  selectedClusterIds: [],
};

export function pickSnapshot(c: StudioControls): StudioSnapshot {
  return {
    level: c.level,
    finish: c.finish,
    redIntensity: c.redIntensity,
    blueSharpness: c.blueSharpness,
    skinTanAmount: c.skinTanAmount,
    skinContourAmount: c.skinContourAmount,
    skinHighlightIntensity: c.skinHighlightIntensity,
    skinHighlightTone: c.skinHighlightTone,
    skinTanUndertone: c.skinTanUndertone,
    autoSyncFace: c.autoSyncFace,
    preserveBlush: c.preserveBlush,
    subtleFaceGloss: c.subtleFaceGloss,
    scope: c.scope,
    blackEdgeSuppression: c.blackEdgeSuppression,
    outfitFinish: c.outfitFinish,
    stockingTintHex: c.stockingTintHex,
    stockingSheer: c.stockingSheer,
    stockingTarget: c.stockingTarget,
    wetFx: c.wetFx,
    recolor: c.recolor,
    recolorLayers: c.recolorLayers,
    clusterK: c.clusterK,
    selectedClusterIds: c.selectedClusterIds,
    customUvSeed: c.customUvSeed,
    variantMode: c.variantMode,
    variantHotkey: c.variantHotkey,
  };
}

function finishFromFlags(grainy?: boolean, overlay?: boolean): GlossyFinish {
  return grainy ? 'wet' : overlay ? 'pores' : 'smooth';
}

function signedTanAmount(tan?: number, brighten?: number): number {
  return (brighten ?? 0) > 0 ? -(brighten ?? 0) : (tan ?? 0);
}

/**
 * Hydrates recolor layers from either multi-layer `recolor_layers` or legacy single `recolor`,
 * migrating legacy top-level `custom_uv_seed` onto layer 0 when a single unseeded custom_uv layer exists.
 */
export function hydrateRecolorLayers(
  rawLayers: readonly RecolorParams[] | null | undefined,
  legacyRecolor: RecolorParams | null | undefined,
  legacySeed: CustomUvSeed | null | undefined,
): RecolorParams[] {
  const layers = getActiveRecolorLayers(rawLayers, legacyRecolor);
  if (!legacySeed) return layers;
  const uvIndices = layers
    .map((l, idx) => (l.target === 'custom_uv' ? idx : -1))
    .filter((idx) => idx >= 0);
  if (uvIndices.length === 1 && !layers[uvIndices[0]!]!.custom_uv_seed) {
    return layers.map((l, idx) =>
      idx === uvIndices[0] ? { ...l, custom_uv_seed: legacySeed } : l,
    );
  }
  return layers;
}

export function firstCustomUvSeed(layers: readonly RecolorParams[]): CustomUvSeed | null {
  return layers.find((l) => l.target === 'custom_uv' && l.custom_uv_seed)?.custom_uv_seed ?? null;
}

export function controlsFromActiveState(active: GlossyActiveState): StudioControls {
  const recolorLayers = hydrateRecolorLayers(
    active.recolor_layers,
    active.recolor,
    active.custom_uv_seed,
  );
  const recolor = recolorLayers[0] ?? active.recolor ?? DEFAULT_RECOLOR;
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
    skinHighlightIntensity: active.skin_highlight_intensity ?? null,
    skinHighlightTone: active.skin_highlight_tone ?? 'auto',
    skinTanUndertone: active.skin_tan_undertone ?? 'warm',
    autoSyncFace: active.auto_sync_face ?? true,
    preserveBlush: active.preserve_blush ?? true,
    subtleFaceGloss: active.subtle_face_gloss ?? false,
    ...normalizeOutfit(active.outfit_finish, active.stocking_sheer),
    stockingTintHex: active.stocking_tint_hex ?? DEFAULT_STOCKING_TINT_HEX,
    stockingTarget: active.stocking_target ?? 'auto',
    variantMode: Boolean(active.variant_mode),
    variantHotkey: active.variant_hotkey ?? DEFAULT_VARIANT_HOTKEY,
    wetFx: active.wet_fx ?? DEFAULT_WET_FX,
    recolor,
    recolorLayers,
    customUvSeed: firstCustomUvSeed(recolorLayers) ?? active.custom_uv_seed ?? null,
    clusterK: active.cluster_k ?? 4,
    selectedClusterIds,
  };
}

export function defaultControlsForGame(gameType: number): StudioControls {
  const def = LEVEL_DEFAULTS.level_3;
  return {
    ...DEFAULT_CONTROLS,
    redIntensity: def.r,
    blueSharpness: gameType !== GAME_TYPE_ZZMI ? def.gimiB : def.zzmiB,
  };
}

export function controlsFromParams(prev: StudioControls, p: GlossySkinParams): StudioControls {
  const recolorLayers = hydrateRecolorLayers(p.recolor_layers, p.recolor, p.custom_uv_seed);
  const recolor = recolorLayers[0] ?? p.recolor ?? DEFAULT_RECOLOR;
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
    skinHighlightIntensity: p.skin_highlight_intensity ?? null,
    skinHighlightTone: p.skin_highlight_tone ?? 'auto',
    skinTanUndertone: p.skin_tan_undertone ?? 'warm',
    autoSyncFace: p.auto_sync_face ?? true,
    preserveBlush: p.preserve_blush ?? true,
    subtleFaceGloss: p.subtle_face_gloss ?? false,
    ...normalizeOutfit(p.outfit_finish, p.stocking_sheer),
    stockingTintHex: p.stocking_tint_hex ?? DEFAULT_STOCKING_TINT_HEX,
    stockingTarget: p.stocking_target ?? 'auto',
    wetFx: p.wet_fx ?? DEFAULT_WET_FX,
    recolor,
    recolorLayers,
    clusterK: p.cluster_k ?? 4,
    customUvSeed: firstCustomUvSeed(recolorLayers) ?? p.custom_uv_seed ?? null,
    selectedClusterIds: p.selected_cluster_ids ?? [],
    variantMode: p.variant_mode ?? false,
    variantHotkey: p.variant_hotkey ?? DEFAULT_VARIANT_HOTKEY,
  };
}

export function controlsFromRecipe(
  prev: StudioControls,
  recipe: StudioRecipePreset,
  usesRedAndBlue: boolean,
): StudioControls {
  const cfg = isPresetLevel(recipe.level) ? LEVEL_DEFAULTS[recipe.level] : null;
  const recolorLayers = getActiveRecolorLayers(recipe.recolorLayers, recipe.recolor);
  return {
    ...prev,
    level: recipe.level,
    redIntensity: cfg ? cfg.r : (recipe.redIntensity ?? prev.redIntensity),
    blueSharpness: cfg
      ? usesRedAndBlue
        ? cfg.gimiB
        : cfg.zzmiB
      : (recipe.blueSharpness ?? prev.blueSharpness),
    finish: recipe.finish,
    skinTanAmount: recipe.skinTanAmount,
    skinContourAmount: recipe.skinContourAmount,
    skinHighlightIntensity: recipe.skinHighlightIntensity ?? null,
    skinHighlightTone: recipe.skinHighlightTone ?? 'auto',
    skinTanUndertone: recipe.skinTanUndertone,
    ...normalizeOutfit(recipe.outfitFinish, recipe.stockingSheer),
    stockingTintHex: recipe.stockingTintHex ?? DEFAULT_STOCKING_TINT_HEX,
    stockingTarget: recipe.stockingTarget ?? 'auto',
    wetFx: recipe.wetFx,
    recolor: recolorLayers[0] ?? recipe.recolor,
    recolorLayers,
    customUvSeed: firstCustomUvSeed(recolorLayers),
  };
}

export function buildGlossyParams(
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
    skin_highlight_intensity: c.skinHighlightIntensity,
    skin_highlight_tone: c.skinHighlightTone,
    skin_tan_undertone: c.skinTanUndertone,
    auto_sync_face: c.autoSyncFace,
    preserve_blush: c.preserveBlush,
    subtle_face_gloss: c.subtleFaceGloss,
    outfit_finish: c.outfitFinish,
    wet_fx: c.wetFx,
    recolor: activeRecolorList[0] ?? c.recolor,
    recolor_layers: c.recolorLayers,
    custom_uv_seed: firstCustomUvSeed(activeRecolorList),
    selected_cluster_id: c.selectedClusterIds[0] ?? null,
    cluster_k: c.clusterK,
    selected_cluster_ids: c.selectedClusterIds,
    stocking_tint_hex: c.stockingSheer > 0 ? c.stockingTintHex : null,
    stocking_sheer: c.stockingSheer,
    stocking_target: c.stockingTarget,
    variant_mode: c.variantMode,
    variant_hotkey: c.variantMode ? c.variantHotkey : null,
  };
}

export function applyUvSeedToLayers(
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
  const clampedIdx = Math.max(0, Math.min(activeUvLayerIdx, uvIndices.length - 1));
  const targetIdx = uvIndices[clampedIdx]!;
  return base.map((l, idx) => (idx === targetIdx ? { ...l, custom_uv_seed: nextSeed } : l));
}

export function computeSphereStrength(c: StudioControls, usesRedAndBlue: boolean): number {
  if (c.level === 'none') return 0;
  if (isPresetLevel(c.level)) return LEVEL_DEFAULTS[c.level].sphereStrength;
  return usesRedAndBlue
    ? Math.max(0.1, Math.min(1, (c.redIntensity - 80) / 145))
    : Math.max(0.1, Math.min(1, (c.blueSharpness - 80) / 175));
}
