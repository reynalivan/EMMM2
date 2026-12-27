import type {
  GlossyPreset,
  HairSheenPreset,
  OutfitFinishPreset,
  RecolorParams,
  SkinHighlightTone,
  SkinTanUndertone,
  StockingTargetMode,
  WetFxParams,
} from '@/shared/api/tauri/bindings.gen';
import type { GlossyFinish } from './studioConstants';

const STORAGE_KEY = 'emmm:material-studio-presets:v1';
const MAX_CUSTOM_RECIPES = 32;

function persistCustomRecipes(recipes: StudioRecipePreset[]): boolean {
  try {
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify(recipes));
    return true;
  } catch {
    return false;
  }
}

export interface RecipeBodyShapePayload {
  chest: number;
  waist_belly: number;
  hips: number;
  thighs: number;
  anti_clip_conform?: boolean;
  recompute_normals?: boolean;
  chest_multiplier?: number;
  chest_jiggle?: number;
}

export interface StudioRecipePreset {
  id: string;
  name: string;
  builtIn?: boolean;
  level: GlossyPreset;
  finish: GlossyFinish;
  redIntensity?: number;
  blueSharpness?: number;
  skinTanAmount: number;
  skinContourAmount: number;
  skinHighlightIntensity?: number | null;
  skinHighlightTone?: SkinHighlightTone;
  skinTanUndertone: SkinTanUndertone;
  outfitFinish: OutfitFinishPreset;
  stockingTintHex?: string | null;
  stockingSheer?: number;
  stockingTarget?: StockingTargetMode;
  wetFx: WetFxParams;
  recolor: RecolorParams;
  recolorLayers?: RecolorParams[];
  bodyShape?: RecipeBodyShapePayload | null;
}

const VALID_LEVELS = new Set<string>([
  'none',
  'level_1',
  'level_2',
  'level_3',
  'level_4',
  'level_5',
  'custom',
]);
const VALID_FINISHES = new Set<string>(['smooth', 'pores', 'wet']);
const VALID_UNDERTONES = new Set<string>(['warm', 'neutral', 'cool']);
const VALID_OUTFIT_FINISH = new Set<string>([
  'off',
  'matte',
  'satin',
  'latex',
  'metallic',
  'stocking_sheen',
]);
const VALID_WET_PRESET = new Set<string>(['off', 'light_mist', 'sweaty', 'soaked']);
const VALID_RECOLOR_TARGET = new Set<string>(['off', 'hair', 'outfit', 'custom_uv']);
const VALID_HAIR_SHEEN = new Set<string>(['off', 'soft', 'silk', 'glossy']);
const VALID_HIGHLIGHT_TONES = new Set<string>(['auto', 'warm_gold', 'neutral', 'crisp_wet']);
const VALID_STOCKING_TARGETS = new Set<string>(['auto', 'leg_skin', 'leg_cloth']);
const HEX_COLOR_RE = /^#[0-9a-fA-F]{6}$/;

function optionalHex(val: unknown): string | null {
  return typeof val === 'string' && HEX_COLOR_RE.test(val) ? val : null;
}

function normalizeRecolorLayer(raw: Record<string, unknown>): RecolorParams {
  const target =
    typeof raw.target === 'string' && VALID_RECOLOR_TARGET.has(raw.target)
      ? (raw.target as RecolorParams['target'])
      : 'off';
  const sheen =
    typeof raw.hair_sheen === 'string' && VALID_HAIR_SHEEN.has(raw.hair_sheen)
      ? (raw.hair_sheen as HairSheenPreset)
      : 'off';
  const shadowHex = optionalHex(raw.shadow_hex);
  const highlightHex = optionalHex(raw.highlight_hex);
  const tipHex = optionalHex(raw.tip_hex);
  return {
    target,
    preset: typeof raw.preset === 'string' ? (raw.preset as RecolorParams['preset']) : 'blue',
    target_hex: optionalHex(raw.target_hex) ?? '#3b82f6',
    strength: clampNum(raw.strength, 0, 100, 85),
    preserve_metallic: raw.preserve_metallic !== false,
    exclude_mode: Boolean(raw.exclude_mode),
    ...(shadowHex ? { shadow_hex: shadowHex } : {}),
    ...(highlightHex ? { highlight_hex: highlightHex } : {}),
    ...(tipHex ? { tip_hex: tipHex } : {}),
    gradient_start: clampNum(raw.gradient_start, 0, 100, 52),
    gradient_fade: clampNum(raw.gradient_fade, 5, 100, 35),
    gradient_mix: clampNum(raw.gradient_mix, 0, 100, 0),
    hair_sheen: sheen,
    strand_contrast: clampNum(raw.strand_contrast, -30, 50, 0),
    strand_depth: clampNum(raw.strand_depth, 0, 100, 0),
    exclude_hair_accessories: raw.exclude_hair_accessories !== false,
  };
}

function clampNum(val: unknown, min: number, max: number, fallback: number): number {
  const n = typeof val === 'number' && Number.isFinite(val) ? val : fallback;
  return Math.max(min, Math.min(max, Math.round(n)));
}

function normalizeRecipe(raw: unknown): StudioRecipePreset | null {
  if (!raw || typeof raw !== 'object') return null;
  const r = raw as Record<string, unknown>;
  const name = typeof r.name === 'string' ? r.name.trim().slice(0, 48) : '';
  if (!name) return null;
  const id =
    typeof r.id === 'string' && r.id.trim()
      ? r.id.trim()
      : `custom-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`;
  const rawWet = (r.wetFx && typeof r.wetFx === 'object' ? r.wetFx : {}) as Record<string, unknown>;
  const rawRecolor = (r.recolor && typeof r.recolor === 'object' ? r.recolor : {}) as Record<
    string,
    unknown
  >;
  const tintHex =
    typeof r.stockingTintHex === 'string' && HEX_COLOR_RE.test(r.stockingTintHex)
      ? r.stockingTintHex
      : null;
  const wetPreset =
    typeof rawWet.preset === 'string' && VALID_WET_PRESET.has(rawWet.preset)
      ? (rawWet.preset as WetFxParams['preset'])
      : 'off';
  const normalizedLevel =
    typeof r.level === 'string' ? r.level.replace(/^level([1-5])$/, 'level_$1') : '';
  return {
    id,
    name,
    level: VALID_LEVELS.has(normalizedLevel) ? (normalizedLevel as GlossyPreset) : 'level_3',
    finish:
      typeof r.finish === 'string' && VALID_FINISHES.has(r.finish)
        ? (r.finish as GlossyFinish)
        : 'smooth',
    ...(typeof r.redIntensity === 'number' && Number.isFinite(r.redIntensity)
      ? { redIntensity: clampNum(r.redIntensity, 0, 255, 190) }
      : {}),
    ...(typeof r.blueSharpness === 'number' && Number.isFinite(r.blueSharpness)
      ? { blueSharpness: clampNum(r.blueSharpness, 0, 255, 90) }
      : {}),
    skinTanAmount: clampNum(r.skinTanAmount, -100, 100, 0),
    skinContourAmount: clampNum(r.skinContourAmount, 0, 100, 0),
    ...(typeof r.skinHighlightIntensity === 'number' && Number.isFinite(r.skinHighlightIntensity)
      ? { skinHighlightIntensity: clampNum(r.skinHighlightIntensity, 0, 100, 0) }
      : {}),
    ...(typeof r.skinHighlightTone === 'string' && VALID_HIGHLIGHT_TONES.has(r.skinHighlightTone)
      ? { skinHighlightTone: r.skinHighlightTone as SkinHighlightTone }
      : {}),
    skinTanUndertone:
      typeof r.skinTanUndertone === 'string' && VALID_UNDERTONES.has(r.skinTanUndertone)
        ? (r.skinTanUndertone as SkinTanUndertone)
        : 'warm',
    outfitFinish:
      typeof r.outfitFinish === 'string' && VALID_OUTFIT_FINISH.has(r.outfitFinish)
        ? (r.outfitFinish as OutfitFinishPreset)
        : 'off',
    stockingTintHex: tintHex,
    stockingSheer: clampNum(r.stockingSheer, 0, 100, 0),
    ...(typeof r.stockingTarget === 'string' && VALID_STOCKING_TARGETS.has(r.stockingTarget)
      ? { stockingTarget: r.stockingTarget as StockingTargetMode }
      : {}),
    wetFx: {
      preset: wetPreset,
      density: clampNum(rawWet.density, 0, 100, 0),
      streak: clampNum(rawWet.streak, 0, 100, 0),
      wet_clothes: Boolean(rawWet.wet_clothes),
      sheer_damp: clampNum(rawWet.sheer_damp, 0, 30, 0),
    },
    recolor: normalizeRecolorLayer(rawRecolor),
    ...(Array.isArray(r.recolorLayers)
      ? {
          recolorLayers: r.recolorLayers
            .filter((item): item is Record<string, unknown> =>
              Boolean(item && typeof item === 'object'),
            )
            .map((layer) => normalizeRecolorLayer(layer))
            .filter((layer) => layer.target !== 'off' && layer.strength > 0),
        }
      : {}),
    ...(r.bodyShape && typeof r.bodyShape === 'object'
      ? {
          bodyShape: {
            chest: clampNum((r.bodyShape as Record<string, unknown>).chest, -30, 120, 0),
            waist_belly: clampNum((r.bodyShape as Record<string, unknown>).waist_belly, -35, 45, 0),
            hips: clampNum((r.bodyShape as Record<string, unknown>).hips, -25, 60, 0),
            thighs: clampNum((r.bodyShape as Record<string, unknown>).thighs, -25, 60, 0),
            anti_clip_conform: (r.bodyShape as Record<string, unknown>).anti_clip_conform !== false,
            recompute_normals: (r.bodyShape as Record<string, unknown>).recompute_normals !== false,
            chest_multiplier:
              (r.bodyShape as Record<string, unknown>).chest_multiplier === 4
                ? 4
                : (r.bodyShape as Record<string, unknown>).chest_multiplier === 2
                  ? 2
                  : 1,
            chest_jiggle: clampNum(
              (r.bodyShape as Record<string, unknown>).chest_jiggle,
              0,
              100,
              0,
            ),
          },
        }
      : {}),
  };
}

function uniqueRecipeId(prefix: string): string {
  const rand =
    typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function'
      ? crypto.randomUUID().slice(0, 8)
      : Math.random().toString(36).slice(2, 10);
  return `${prefix}-${Date.now()}-${rand}`;
}

export function exportRecipesJson(recipes: StudioRecipePreset[]): string {
  const customOnly = recipes.filter((r) => !r.builtIn);
  const payload = {
    version: 2,
    recipes: customOnly.length > 0 ? customOnly : recipes,
  };
  return JSON.stringify(payload, null, 2);
}

export function importRecipesJson(rawJson: string): {
  recipes: StudioRecipePreset[];
  imported: number;
} {
  const parsed = JSON.parse(rawJson) as unknown;
  const arr = Array.isArray(parsed)
    ? parsed
    : parsed &&
        typeof parsed === 'object' &&
        Array.isArray((parsed as { recipes?: unknown }).recipes)
      ? (parsed as { recipes: unknown[] }).recipes
      : null;
  if (!arr) {
    throw new Error('Invalid recipe JSON format');
  }
  const existing = loadSavedRecipes().filter((r) => !r.builtIn);
  const existingNames = new Set(existing.map((r) => r.name.toLowerCase()));
  const builtInNames = new Set(BUILT_IN_RECIPES.map((r) => r.name.toLowerCase()));
  const added: StudioRecipePreset[] = [];
  for (const item of arr) {
    const clean = normalizeRecipe(item);
    if (!clean) continue;
    const key = clean.name.toLowerCase();
    if (existingNames.has(key) || builtInNames.has(key)) continue;
    clean.id = uniqueRecipeId('imported');
    existingNames.add(key);
    added.push(clean);
  }
  const merged = [...existing, ...added].slice(-MAX_CUSTOM_RECIPES);
  persistCustomRecipes(merged);
  return { recipes: [...BUILT_IN_RECIPES, ...merged], imported: added.length };
}

export const BUILT_IN_RECIPES: StudioRecipePreset[] = [
  {
    id: 'builtin-summer-wet-bronze',
    name: 'Summer Wet Bronze',
    builtIn: true,
    level: 'level_4',
    finish: 'wet',
    skinTanAmount: 65,
    skinContourAmount: 35,
    skinTanUndertone: 'warm',
    outfitFinish: 'off',
    wetFx: { preset: 'sweaty', density: 62, streak: 45, wet_clothes: true, sheer_damp: 10 },
    recolor: { target: 'off', preset: 'blue', target_hex: '#3b82f6', strength: 85 },
  },
  {
    id: 'builtin-latex-midnight',
    name: 'Latex Midnight',
    builtIn: true,
    level: 'level_3',
    finish: 'smooth',
    skinTanAmount: 0,
    skinContourAmount: 20,
    skinTanUndertone: 'neutral',
    outfitFinish: 'latex',
    wetFx: { preset: 'off', density: 0, streak: 0, wet_clothes: false, sheer_damp: 0 },
    recolor: { target: 'outfit', preset: 'black', target_hex: '#1e1b22', strength: 90 },
  },
  {
    id: 'builtin-porcelain-glow',
    name: 'Porcelain Glow',
    builtIn: true,
    level: 'level_2',
    finish: 'pores',
    skinTanAmount: -55,
    skinContourAmount: 25,
    skinTanUndertone: 'cool',
    outfitFinish: 'satin',
    wetFx: { preset: 'off', density: 0, streak: 0, wet_clothes: false, sheer_damp: 0 },
    recolor: { target: 'off', preset: 'blue', target_hex: '#3b82f6', strength: 85 },
  },
  {
    id: 'builtin-sheer-black-stocking',
    name: 'Sheer Black Nylon',
    builtIn: true,
    level: 'level_2',
    finish: 'smooth',
    skinTanAmount: 0,
    skinContourAmount: 15,
    skinTanUndertone: 'neutral',
    outfitFinish: 'off',
    stockingTintHex: '#1a161c',
    stockingSheer: 65,
    wetFx: { preset: 'off', density: 0, streak: 0, wet_clothes: false, sheer_damp: 0 },
    recolor: { target: 'off', preset: 'blue', target_hex: '#3b82f6', strength: 85 },
  },
  {
    id: 'builtin-beach-hourglass',
    name: 'Beach Hourglass',
    builtIn: true,
    level: 'level_4',
    finish: 'wet',
    skinTanAmount: 55,
    skinContourAmount: 30,
    skinTanUndertone: 'warm',
    outfitFinish: 'off',
    wetFx: { preset: 'sweaty', density: 58, streak: 40, wet_clothes: true, sheer_damp: 10 },
    recolor: { target: 'off', preset: 'blue', target_hex: '#3b82f6', strength: 85 },
    bodyShape: {
      chest: 25,
      waist_belly: -22,
      hips: 28,
      thighs: 22,
      anti_clip_conform: true,
      recompute_normals: true,
    },
  },
];

export function loadSavedRecipes(): StudioRecipePreset[] {
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY);
    if (!raw) return BUILT_IN_RECIPES;
    const parsed = JSON.parse(raw) as unknown;
    if (!Array.isArray(parsed)) return BUILT_IN_RECIPES;
    const seenIds = new Set<string>(BUILT_IN_RECIPES.map((r) => r.id));
    const custom: StudioRecipePreset[] = [];
    for (const item of parsed) {
      // Stored recipes may predate the current schema; normalize before anything dereferences them.
      const clean = normalizeRecipe(item);
      if (!clean || seenIds.has(clean.id)) continue;
      seenIds.add(clean.id);
      custom.push(clean);
    }
    return [...BUILT_IN_RECIPES, ...custom];
  } catch {
    return BUILT_IN_RECIPES;
  }
}

export function saveCustomRecipe(recipe: Omit<StudioRecipePreset, 'id' | 'builtIn'>): {
  recipes: StudioRecipePreset[];
  persisted: boolean;
} {
  const existing = loadSavedRecipes().filter((r) => !r.builtIn);
  const next: StudioRecipePreset = {
    ...recipe,
    id: uniqueRecipeId('custom'),
  };
  const updated = [...existing, next].slice(-MAX_CUSTOM_RECIPES);
  const persisted = persistCustomRecipes(updated);
  return { recipes: [...BUILT_IN_RECIPES, ...updated], persisted };
}

export function deleteCustomRecipe(id: string): StudioRecipePreset[] {
  const remaining = loadSavedRecipes().filter((r) => !r.builtIn && r.id !== id);
  persistCustomRecipes(remaining);
  return [...BUILT_IN_RECIPES, ...remaining];
}
