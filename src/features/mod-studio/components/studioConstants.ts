import type {
  GlossyActiveState,
  GlossyPreset,
  OutfitFinishPreset,
  RecolorParams,
  RecolorPreset,
  RecolorTarget,
  WetFxParams,
  WetPreset,
} from '@/shared/api/tauri/bindings.gen';

export const GAME_TYPE_ZZMI = 3;

export type PresetLevel = Exclude<GlossyPreset, 'none' | 'custom'>;
export type GlossyFinish = 'smooth' | 'pores' | 'wet';
export type StudioTab =
  'looks' | 'skin' | 'wet_cloth' | 'recolor' | 'body_shape' | 'parts_keys' | 'fix_tools';

export const DEFAULT_WET_FX: WetFxParams = {
  preset: 'off',
  density: 0,
  streak: 0,
  wet_clothes: false,
  sheer_damp: 0,
};

export const DEFAULT_RECOLOR: RecolorParams = {
  target: 'off',
  preset: 'blue',
  target_hex: '#3b82f6',
  strength: 85,
};

export const LEVEL_DEFAULTS: Record<
  PresetLevel,
  {
    shortLabel: string;
    i18nKey: string;
    r: number;
    gimiB: number;
    zzmiB: number;
    sphereStrength: number;
  }
> = {
  level_1: {
    shortLabel: 'Lv 1',
    i18nKey: 'level_1',
    r: 135,
    gimiB: 55,
    zzmiB: 125,
    sphereStrength: 0.25,
  },
  level_2: {
    shortLabel: 'Lv 2',
    i18nKey: 'level_2',
    r: 165,
    gimiB: 75,
    zzmiB: 160,
    sphereStrength: 0.45,
  },
  level_3: {
    shortLabel: 'Lv 3',
    i18nKey: 'level_3',
    r: 190,
    gimiB: 90,
    zzmiB: 190,
    sphereStrength: 0.65,
  },
  level_4: {
    shortLabel: 'Lv 4',
    i18nKey: 'level_4',
    r: 210,
    gimiB: 105,
    zzmiB: 220,
    sphereStrength: 0.82,
  },
  level_5: {
    shortLabel: 'Lv 5',
    i18nKey: 'level_5',
    r: 224,
    gimiB: 120,
    zzmiB: 245,
    sphereStrength: 1.0,
  },
};

export const LEVEL_LIST: PresetLevel[] = ['level_1', 'level_2', 'level_3', 'level_4', 'level_5'];
export const FINISH_LIST: GlossyFinish[] = ['smooth', 'pores', 'wet'];

export const STOCKING_TINT_SWATCHES: { id: string; hex: string }[] = [
  { id: 'black', hex: '#1a161c' },
  { id: 'mocha', hex: '#5c3f34' },
  { id: 'nude', hex: '#c9a38b' },
  { id: 'white', hex: '#eceef2' },
];

export const DEFAULT_STOCKING_TINT_HEX = '#1a161c';
export const DEFAULT_VARIANT_HOTKEY = 'ctrl alt g';

export const OUTFIT_FINISH_LIST: OutfitFinishPreset[] = [
  'off',
  'matte',
  'satin',
  'latex',
  'metallic',
];

export const WET_PRESET_LIST: WetPreset[] = ['off', 'light_mist', 'sweaty', 'soaked'];

export const WET_DEFAULTS: Record<
  Exclude<WetPreset, 'off'>,
  { density: number; streak: number }
> = {
  light_mist: { density: 30, streak: 15 },
  sweaty: { density: 62, streak: 45 },
  soaked: { density: 90, streak: 75 },
};

export const RECOLOR_TARGETS: RecolorTarget[] = ['off', 'hair', 'outfit', 'custom_uv'];

export const RECOLOR_SWATCHES: { id: Exclude<RecolorPreset, 'custom'>; hex: string }[] = [
  { id: 'black', hex: '#1e1b22' },
  { id: 'white', hex: '#f1f5f9' },
  { id: 'blonde', hex: '#f5d07a' },
  { id: 'pink', hex: '#f472b6' },
  { id: 'red', hex: '#dc2626' },
  { id: 'blue', hex: '#3b82f6' },
  { id: 'purple', hex: '#8b5cf6' },
  { id: 'emerald', hex: '#10b981' },
];

export function isPresetLevel(choice: GlossyPreset): choice is PresetLevel {
  return choice !== 'none' && choice !== 'custom';
}

/** Shared active-effect badge summary used by both sidebar status pill and modal header. */
export function formatActiveStudioParts(
  activeState: GlossyActiveState | null | undefined,
  bodyShapeActive: boolean,
  t: (key: string, params?: Record<string, unknown>) => string,
  customLabel = 'Custom',
): string[] {
  const parts: string[] = [];
  if (activeState) {
    if (activeState.preset === 'custom') parts.push(customLabel);
    else if (activeState.preset !== 'none') {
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
    if (activeState.outfit_finish && activeState.outfit_finish !== 'off') {
      parts.push(t(`glossy_skin.outfit_${activeState.outfit_finish}`));
    }
    if (activeState.wet_fx && activeState.wet_fx.preset !== 'off') {
      parts.push(t(`glossy_skin.wet_${activeState.wet_fx.preset}`));
    }
    if (activeState.recolor && activeState.recolor.target !== 'off') {
      parts.push(t('glossy_skin.recolor_badge'));
    }
  }
  if (bodyShapeActive) {
    parts.push(t('glossy_skin.tab_body_shape'));
  }
  return parts;
}
