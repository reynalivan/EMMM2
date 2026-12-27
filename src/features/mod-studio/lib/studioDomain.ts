import type {
  BodyShapeParams,
  GlossyActiveState,
  GlossyPreset,
  GlossyTargetEntry,
  OutfitFinishPreset,
  RecolorParams,
  SkinTanUndertone,
  WetPreset,
} from '@/shared/api/tauri/bindings.gen';
import type { Mod3dPickedMesh } from '@/features/mod-3d-viewer/@x/mod-studio';
import type { StudioRecipePreset } from '../components/presetStorage';
import { GAME_TYPE_ZZMI, isPresetLevel, LEVEL_DEFAULTS } from '../components/studioConstants';

/** Supported XXMI game types: GIMI (0), SRMI (1), ZZMI (3), EFMI (4), HIMI (5). */
export const SUPPORTED_MOD_STUDIO_GAME_TYPES = new Set<number>([0, 1, 3, 4, 5]);

export function isModStudioSupportedGameType(gameType: number | null | undefined): boolean {
  return typeof gameType === 'number' && SUPPORTED_MOD_STUDIO_GAME_TYPES.has(gameType);
}

const HAIR_PATH_TOKENS = ['hair', 'bangs', 'ponytail', 'twintail', 'braid', 'ahoge'];

export function isHairEntryPath(relPath: string, gameType?: number): boolean {
  const fileName = (relPath.split(/[/\\]/).pop() ?? relPath).toLowerCase();
  if (fileName.includes('face') || fileName.includes('headless')) return false;
  if (HAIR_PATH_TOKENS.some((tok) => fileName.includes(tok))) return true;
  // In SRMI (1) and ZZMI (3), `*Head*` is the character's Face, never hair.
  if (gameType !== 1 && gameType !== GAME_TYPE_ZZMI && fileName.includes('head')) return true;
  return false;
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

export function getActiveRecolorLayers(
  recolorLayers?: readonly RecolorParams[] | null,
  legacyRecolor?: RecolorParams | null,
): RecolorParams[] {
  if (recolorLayers && recolorLayers.length > 0) {
    return recolorLayers.filter(
      (l) => l.target !== 'off' && (Boolean(l.exclude_mode) || (l.strength ?? 0) > 0),
    );
  }
  if (
    legacyRecolor &&
    legacyRecolor.target !== 'off' &&
    (Boolean(legacyRecolor.exclude_mode) || (legacyRecolor.strength ?? 0) > 0)
  ) {
    return [legacyRecolor];
  }
  return [];
}

export function hasActiveBodyShapeParams(
  params:
    | Pick<BodyShapeParams, 'chest' | 'waist_belly' | 'hips' | 'thighs' | 'chest_jiggle'>
    | null
    | undefined,
): boolean {
  if (!params) return false;
  return (
    (params.chest ?? 0) !== 0 ||
    (params.waist_belly ?? 0) !== 0 ||
    (params.hips ?? 0) !== 0 ||
    (params.thighs ?? 0) !== 0 ||
    (params.chest_jiggle ?? 0) > 0
  );
}

function normalizeRelPath(relPath: string): string {
  return relPath.replace(/\\/g, '/').replace(/^\.\//, '').toLowerCase();
}

export function findEntryForPickedHit(
  entries: readonly GlossyTargetEntry[],
  hit: Pick<Mod3dPickedMesh, 'lightMapRelPath' | 'diffuseRelPath'>,
  preferDiffuse = false,
): GlossyTargetEntry | null {
  const findByRel = (relPath: string | null): GlossyTargetEntry | null => {
    if (!relPath) return null;
    const norm = normalizeRelPath(relPath);
    const base = norm.split('/').pop();
    return (
      entries.find((e) => {
        const eNorm = normalizeRelPath(e.rel_path);
        if (eNorm === norm) return true;
        const eBase = eNorm.split('/').pop();
        return Boolean(base && eBase && eBase === base);
      }) ??
      entries.find((e) => {
        if (!e.paired_diffuse_rel_path) return false;
        const pNorm = normalizeRelPath(e.paired_diffuse_rel_path);
        const pBase = pNorm.split('/').pop();
        return pNorm === norm || Boolean(base && pBase && pBase === base);
      }) ??
      null
    );
  };
  return preferDiffuse
    ? (findByRel(hit.diffuseRelPath) ?? findByRel(hit.lightMapRelPath))
    : (findByRel(hit.lightMapRelPath) ?? findByRel(hit.diffuseRelPath));
}

export type StudioTranslator = (key: string, params?: Record<string, unknown>) => string;

/** Shared active-effect badge summary used by both sidebar status pill and modal header. */
export function formatActiveStudioParts(
  activeState: GlossyActiveState | null | undefined,
  bodyShapeActive: boolean,
  t: StudioTranslator,
  customLabel?: string,
): string[] {
  const parts: string[] = [];
  if (activeState) {
    if (activeState.preset === 'custom') {
      parts.push(customLabel ?? t('glossy_skin.summary_custom'));
    } else if (activeState.preset !== 'none') {
      parts.push(LEVEL_DEFAULTS[activeState.preset].shortLabel);
    }
    if ((activeState.skin_brighten_amount ?? 0) > 0) {
      parts.push(t('glossy_skin.skin_brighten_badge', { pct: activeState.skin_brighten_amount }));
    }
    if ((activeState.skin_tan_amount ?? 0) > 0) {
      parts.push(t('glossy_skin.tan_badge', { pct: activeState.skin_tan_amount }));
    }
    if ((activeState.skin_contour_amount ?? 0) > 0) {
      parts.push(t('glossy_skin.contour_badge', { pct: activeState.skin_contour_amount }));
    }
    if ((activeState.skin_highlight_intensity ?? 0) > 0) {
      parts.push(t('glossy_skin.highlight_badge', { pct: activeState.skin_highlight_intensity }));
    }
    const { outfitFinish, stockingSheer } = normalizeOutfit(
      activeState.outfit_finish,
      activeState.stocking_sheer,
    );
    if (outfitFinish !== 'off') {
      parts.push(t(`glossy_skin.outfit_${outfitFinish}`));
    }
    if (stockingSheer > 0) {
      parts.push(t('glossy_skin.stocking_badge', { pct: stockingSheer }));
    }
    if (activeState.wet_fx && activeState.wet_fx.preset !== 'off') {
      parts.push(t(`glossy_skin.wet_${activeState.wet_fx.preset}`));
    }
    if (getActiveRecolorLayers(activeState.recolor_layers, activeState.recolor).length > 0) {
      parts.push(t('glossy_skin.recolor_badge'));
    }
  }
  if (bodyShapeActive) {
    parts.push(t('glossy_skin.tab_body_shape'));
  }
  return parts;
}

export interface StudioSummaryInput {
  level: GlossyPreset;
  skinTanAmount?: number;
  skinBrightenAmount?: number;
  wetPreset?: WetPreset;
  outfitFinish?: OutfitFinishPreset;
  stockingSheer?: number;
  recolorLayers?: readonly RecolorParams[] | null;
  recolor?: RecolorParams | null;
  hasBodyShape?: boolean;
  includeOutfitFinish?: boolean;
  includeStocking?: boolean;
}

export function formatStudioSummary(input: StudioSummaryInput, t: StudioTranslator): string {
  const parts: string[] = [];
  if (input.level !== 'none') {
    parts.push(
      isPresetLevel(input.level)
        ? LEVEL_DEFAULTS[input.level].shortLabel
        : t('glossy_skin.summary_custom'),
    );
  }
  const signedTan =
    (input.skinBrightenAmount ?? 0) > 0
      ? -(input.skinBrightenAmount ?? 0)
      : (input.skinTanAmount ?? 0);
  if (signedTan !== 0) {
    parts.push(
      t('glossy_skin.summary_tan', {
        value: signedTan > 0 ? `+${signedTan}` : `${signedTan}`,
      }),
    );
  }
  if (input.wetPreset && input.wetPreset !== 'off') {
    parts.push(t('glossy_skin.summary_wet'));
  }
  const { outfitFinish, stockingSheer } = normalizeOutfit(input.outfitFinish, input.stockingSheer);
  if (input.includeOutfitFinish !== false && outfitFinish !== 'off') {
    parts.push(t(`glossy_skin.outfit_${outfitFinish}`));
  }
  if (input.includeStocking !== false && stockingSheer > 0) {
    parts.push(t('glossy_skin.stocking_badge', { pct: stockingSheer }));
  }
  const colorCount = getActiveRecolorLayers(input.recolorLayers, input.recolor).length;
  if (colorCount > 1) {
    parts.push(t('glossy_skin.summary_colors', { count: colorCount }));
  } else if (colorCount === 1) {
    parts.push(t('glossy_skin.summary_color'));
  }
  if (input.hasBodyShape) {
    parts.push(t('glossy_skin.summary_body'));
  }
  return parts.length > 0 ? parts.join(' · ') : t('glossy_skin.active_normal');
}

export function formatSkinSummary(
  level: GlossyPreset,
  skinTanAmount: number,
  t: StudioTranslator,
): string | null {
  const parts: string[] = [];
  if (level !== 'none') {
    parts.push(
      isPresetLevel(level) ? LEVEL_DEFAULTS[level].shortLabel : t('glossy_skin.summary_custom'),
    );
  }
  if (skinTanAmount !== 0) {
    parts.push(
      t('glossy_skin.summary_tan', {
        value: skinTanAmount > 0 ? `+${skinTanAmount}` : `${skinTanAmount}`,
      }),
    );
  }
  return parts.length > 0 ? parts.join(' · ') : null;
}

export function matchActiveRecipeId(
  recipes: readonly StudioRecipePreset[],
  current: {
    level: GlossyPreset;
    skinTanAmount: number;
    skinTanUndertone: SkinTanUndertone;
    wetPreset: WetPreset;
    outfitFinish: OutfitFinishPreset;
    stockingSheer: number;
    recolor: RecolorParams;
    recolorLayers: readonly RecolorParams[];
    bodyParams: BodyShapeParams;
    bodyIsNeutral: boolean;
  },
): string | null {
  const curLayers = getActiveRecolorLayers(current.recolorLayers, current.recolor);
  return (
    recipes.find((recipe) => {
      const recipeLayers = getActiveRecolorLayers(recipe.recolorLayers, recipe.recolor);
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
        recipe.level === current.level &&
        recipe.skinTanAmount === current.skinTanAmount &&
        recipe.skinTanUndertone === current.skinTanUndertone &&
        recipe.wetFx.preset === current.wetPreset &&
        recipeOutfit === current.outfitFinish &&
        recipeSheer === current.stockingSheer &&
        layersMatch;
      if (!matMatch) return false;
      if (!recipe.bodyShape) return current.bodyIsNeutral;
      return (
        recipe.bodyShape.chest === (current.bodyParams.chest ?? 0) &&
        recipe.bodyShape.waist_belly === (current.bodyParams.waist_belly ?? 0) &&
        recipe.bodyShape.hips === (current.bodyParams.hips ?? 0) &&
        recipe.bodyShape.thighs === (current.bodyParams.thighs ?? 0) &&
        (recipe.bodyShape.chest_multiplier ?? 1) === (current.bodyParams.chest_multiplier ?? 1) &&
        (recipe.bodyShape.chest_jiggle ?? 0) === (current.bodyParams.chest_jiggle ?? 0)
      );
    })?.id ?? null
  );
}
