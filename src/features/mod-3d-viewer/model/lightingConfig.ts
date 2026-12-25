export type LightingPresetId = 'studio' | 'outdoor' | 'sunset' | 'night';

export type WireframeMode = 'fill' | 'wireframe' | 'overlay';

export interface Mod3dLightingConfig {
  preset: LightingPresetId;
  keyLightIntensity: number;
  keyLightAzimuthDeg: number;
  keyLightElevationDeg: number;
  toonShadows: boolean;
  glossyMaterials: boolean;
  glossyIntensity?: number;
  emissionBloom: boolean;
  alphaCutout: boolean;
  wireframe: boolean;
  wireframeMode: WireframeMode;
  recomputeNormals: boolean;
  doubleSided: boolean;
}

export interface LightingPresetPalette {
  id: LightingPresetId;
  backgroundHex: string;
  keyColorHex: string;
  ambientColorHex: string;
  rimColorHex: string;
  shadowTintHex: string;
  fillColorHex: string;
  ambientIntensity: number;
  defaultElevationDeg: number;
  defaultAzimuthDeg: number;
  defaultIntensity: number;
}

export const LIGHTING_PRESETS: Record<LightingPresetId, LightingPresetPalette> = {
  studio: {
    id: 'studio',
    backgroundHex: '#1f2329',
    keyColorHex: '#fff7eb',
    ambientColorHex: '#b9c6db',
    rimColorHex: '#dbe8ff',
    shadowTintHex: '#d4bfd0',
    fillColorHex: '#dce8ff',
    ambientIntensity: 0.9,
    defaultElevationDeg: 42,
    defaultAzimuthDeg: -38,
    defaultIntensity: 1.05,
  },
  outdoor: {
    id: 'outdoor',
    backgroundHex: '#243447',
    keyColorHex: '#fff2df',
    ambientColorHex: '#8ab4e8',
    rimColorHex: '#d8ecff',
    shadowTintHex: '#b8c8e2',
    fillColorHex: '#d8ecff',
    ambientIntensity: 0.95,
    defaultElevationDeg: 50,
    defaultAzimuthDeg: -45,
    defaultIntensity: 1.2,
  },
  sunset: {
    id: 'sunset',
    backgroundHex: '#332028',
    keyColorHex: '#ffa35c',
    ambientColorHex: '#8f6b7a',
    rimColorHex: '#ffbe8a',
    shadowTintHex: '#c8a2b8',
    fillColorHex: '#ffd8c2',
    ambientIntensity: 0.8,
    defaultElevationDeg: 14,
    defaultAzimuthDeg: -65,
    defaultIntensity: 1.15,
  },
  night: {
    id: 'night',
    backgroundHex: '#0f131f',
    keyColorHex: '#9cbcff',
    ambientColorHex: '#3c4c70',
    rimColorHex: '#7da5ff',
    shadowTintHex: '#8fa4cc',
    fillColorHex: '#9bb8e8',
    ambientIntensity: 0.65,
    defaultElevationDeg: 38,
    defaultAzimuthDeg: 30,
    defaultIntensity: 0.75,
  },
};

export const LIGHTING_PRESET_IDS: LightingPresetId[] = ['studio', 'outdoor', 'sunset', 'night'];

export const DEFAULT_LIGHTING_CONFIG: Mod3dLightingConfig = {
  preset: 'studio',
  keyLightIntensity: 1.0,
  keyLightAzimuthDeg: -38,
  keyLightElevationDeg: 42,
  toonShadows: true,
  glossyMaterials: false,
  emissionBloom: false,
  alphaCutout: false,
  wireframe: false,
  wireframeMode: 'fill',
  recomputeNormals: false,
  doubleSided: true,
};

const STORAGE_KEY = 'emmm:mod3d-lighting-config:v2';

function clamp(value: number, min: number, max: number, fallback: number): number {
  if (!Number.isFinite(value)) return fallback;
  return Math.min(max, Math.max(min, value));
}

export function sanitizeLightingConfig(
  input: Partial<Mod3dLightingConfig> | null | undefined,
): Mod3dLightingConfig {
  const base = DEFAULT_LIGHTING_CONFIG;
  const preset = input?.preset && input.preset in LIGHTING_PRESETS ? input.preset : base.preset;

  const wireframeMode: WireframeMode =
    input?.wireframeMode === 'fill' ||
    input?.wireframeMode === 'wireframe' ||
    input?.wireframeMode === 'overlay'
      ? input.wireframeMode
      : input?.wireframe
        ? 'wireframe'
        : base.wireframeMode;

  return {
    preset,
    keyLightIntensity: clamp(
      input?.keyLightIntensity ?? base.keyLightIntensity,
      0,
      1.5,
      base.keyLightIntensity,
    ),
    keyLightAzimuthDeg: clamp(
      input?.keyLightAzimuthDeg ?? base.keyLightAzimuthDeg,
      -180,
      180,
      base.keyLightAzimuthDeg,
    ),
    keyLightElevationDeg: clamp(
      input?.keyLightElevationDeg ?? base.keyLightElevationDeg,
      5,
      85,
      base.keyLightElevationDeg,
    ),
    toonShadows: typeof input?.toonShadows === 'boolean' ? input.toonShadows : base.toonShadows,
    glossyMaterials:
      typeof input?.glossyMaterials === 'boolean' ? input.glossyMaterials : base.glossyMaterials,
    emissionBloom:
      typeof input?.emissionBloom === 'boolean' ? input.emissionBloom : base.emissionBloom,
    alphaCutout: typeof input?.alphaCutout === 'boolean' ? input.alphaCutout : base.alphaCutout,
    wireframe: wireframeMode === 'wireframe',
    wireframeMode,
    recomputeNormals:
      typeof input?.recomputeNormals === 'boolean' ? input.recomputeNormals : base.recomputeNormals,
    doubleSided: typeof input?.doubleSided === 'boolean' ? input.doubleSided : base.doubleSided,
  };
}

export function loadPersistedLightingConfig(gameId?: string | null): Mod3dLightingConfig {
  try {
    const key = gameId ? `${STORAGE_KEY}:${gameId}` : STORAGE_KEY;
    const raw = window.localStorage.getItem(key) ?? window.localStorage.getItem(STORAGE_KEY);
    if (!raw) return DEFAULT_LIGHTING_CONFIG;
    return sanitizeLightingConfig(JSON.parse(raw) as Partial<Mod3dLightingConfig>);
  } catch (error) {
    console.warn('Could not read persisted 3D lighting config:', error);
    return DEFAULT_LIGHTING_CONFIG;
  }
}

export function savePersistedLightingConfig(
  config: Mod3dLightingConfig,
  gameId?: string | null,
): void {
  try {
    const key = gameId ? `${STORAGE_KEY}:${gameId}` : STORAGE_KEY;
    window.localStorage.setItem(key, JSON.stringify(sanitizeLightingConfig(config)));
  } catch (error) {
    console.warn('Could not persist 3D lighting config:', error);
  }
}

export function applyLightingPreset(
  current: Mod3dLightingConfig,
  presetId: LightingPresetId,
): Mod3dLightingConfig {
  const palette = LIGHTING_PRESETS[presetId];
  return sanitizeLightingConfig({
    ...current,
    preset: presetId,
    keyLightIntensity: palette.defaultIntensity,
    keyLightAzimuthDeg: palette.defaultAzimuthDeg,
    keyLightElevationDeg: palette.defaultElevationDeg,
  });
}

export function keyLightDirectionVector(config: Mod3dLightingConfig): [number, number, number] {
  const elevRad = (config.keyLightElevationDeg * Math.PI) / 180;
  const azimRad = (config.keyLightAzimuthDeg * Math.PI) / 180;
  const cosElev = Math.cos(elevRad);
  return [Math.sin(azimRad) * cosElev, Math.sin(elevRad), Math.cos(azimRad) * cosElev];
}
