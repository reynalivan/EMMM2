import type {
  GlossyPreset,
  HairSheenPreset,
  OutfitFinishPreset,
  RecolorParams,
  RecolorPreset,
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

export interface RecolorBuiltinPreset {
  id: Exclude<RecolorPreset, 'custom'>;
  hex: string;
  shadowHex: string;
  highlightHex: string;
  tipHex?: string;
  defaultGradMix?: number;
  defaultContrast: number;
  defaultSheen: HairSheenPreset;
}

/** 20 canonical built-in recolor presets ordered as a 4×5 visual swatch gallery. */
export const RECOLOR_BUILTIN_PRESETS: RecolorBuiltinPreset[] = [
  // Row 1: Ink, Silver, Sakura, Violet, Chestnut
  {
    id: 'ink',
    hex: '#2c2c32',
    shadowHex: '#14141a',
    highlightHex: '#f0d8b2',
    defaultContrast: 10,
    defaultSheen: 'silk',
  },
  {
    id: 'silver',
    hex: '#d8e0f0',
    shadowHex: '#78809c',
    highlightHex: '#f6faff',
    defaultContrast: 0,
    defaultSheen: 'silk',
  },
  {
    id: 'sakura',
    hex: '#f49cb8',
    shadowHex: '#a4466c',
    highlightHex: '#ffefe0',
    tipHex: '#e06e98',
    defaultContrast: 0,
    defaultSheen: 'soft',
  },
  {
    id: 'violet',
    hex: '#7656a8',
    shadowHex: '#3e2668',
    highlightHex: '#ebd2ff',
    defaultContrast: 5,
    defaultSheen: 'silk',
  },
  {
    id: 'chestnut',
    hex: '#985436',
    shadowHex: '#46221c',
    highlightHex: '#f8d8a8',
    defaultContrast: 5,
    defaultSheen: 'soft',
  },
  // Row 2: Honey, Ocean, Lavender, Crimson, Midnight
  {
    id: 'honey',
    hex: '#f4c872',
    shadowHex: '#a86832',
    highlightHex: '#fff6d2',
    defaultContrast: 0,
    defaultSheen: 'silk',
  },
  {
    id: 'ocean',
    hex: '#3e72a8',
    shadowHex: '#18365c',
    highlightHex: '#a4dcff',
    defaultContrast: 5,
    defaultSheen: 'silk',
  },
  {
    id: 'lavender',
    hex: '#946094',
    shadowHex: '#58365c',
    highlightHex: '#e2bee6',
    defaultContrast: -5,
    defaultSheen: 'soft',
  },
  {
    id: 'crimson',
    hex: '#b82436',
    shadowHex: '#641222',
    highlightHex: '#ffb4c4',
    defaultContrast: 10,
    defaultSheen: 'glossy',
  },
  {
    id: 'midnight',
    hex: '#1e2c52',
    shadowHex: '#10182e',
    highlightHex: '#98c2ff',
    tipHex: '#142246',
    defaultContrast: 10,
    defaultSheen: 'silk',
  },
  // Row 3: Emerald, Platinum, Copper, Mint, RoseGold
  {
    id: 'emerald',
    hex: '#328c68',
    shadowHex: '#14483a',
    highlightHex: '#b8f8d8',
    defaultContrast: 5,
    defaultSheen: 'silk',
  },
  {
    id: 'platinum',
    hex: '#ebe8ec',
    shadowHex: '#9c96a4',
    highlightHex: '#fffefc',
    defaultContrast: -15,
    defaultSheen: 'soft',
  },
  {
    id: 'copper',
    hex: '#c65c28',
    shadowHex: '#682816',
    highlightHex: '#ffd8a8',
    defaultContrast: 5,
    defaultSheen: 'silk',
  },
  {
    id: 'mint',
    hex: '#5cd0c8',
    shadowHex: '#1e6e72',
    highlightHex: '#e6ffff',
    defaultContrast: 0,
    defaultSheen: 'silk',
  },
  {
    id: 'rose_gold',
    hex: '#d8a298',
    shadowHex: '#864e52',
    highlightHex: '#fff2e4',
    tipHex: '#c87c8a',
    defaultGradMix: 45,
    defaultContrast: 0,
    defaultSheen: 'soft',
  },
  // Row 4: AshGray, Sunset, Frost, Burgundy, Matcha
  {
    id: 'ash_gray',
    hex: '#9294a4',
    shadowHex: '#4a4c5a',
    highlightHex: '#e8eaf6',
    defaultContrast: -5,
    defaultSheen: 'soft',
  },
  {
    id: 'sunset',
    hex: '#ea763e',
    shadowHex: '#78243c',
    highlightHex: '#ffe6b4',
    tipHex: '#dc5c82',
    defaultGradMix: 72,
    defaultContrast: 5,
    defaultSheen: 'silk',
  },
  {
    id: 'frost',
    hex: '#b8d4f4',
    shadowHex: '#6c86b8',
    highlightHex: '#f8fcff',
    tipHex: '#96b0e4',
    defaultContrast: -5,
    defaultSheen: 'silk',
  },
  {
    id: 'burgundy',
    hex: '#761e3c',
    shadowHex: '#340c1c',
    highlightHex: '#e89cb8',
    defaultContrast: 10,
    defaultSheen: 'soft',
  },
  {
    id: 'matcha',
    hex: '#94b87c',
    shadowHex: '#486646',
    highlightHex: '#e8f8d0',
    defaultContrast: -5,
    defaultSheen: 'soft',
  },
];

export const HAIR_SHEEN_LIST: HairSheenPreset[] = ['off', 'soft', 'silk', 'glossy'];

export function isPresetLevel(choice: GlossyPreset): choice is PresetLevel {
  return choice !== 'none' && choice !== 'custom';
}
