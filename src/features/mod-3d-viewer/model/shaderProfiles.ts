export type Mod3dShaderProfileId =
  'gimi_toon' | 'srmi_toon' | 'zzmi_packed' | 'wwmi_normal_data' | 'generic_unlit';

export interface ShaderProfileDescriptor {
  id: Mod3dShaderProfileId;
  label: string;
  supportsToonRamp: boolean;
  supportsLightMapRgba: boolean;
  normalChannelRole: 'normal_map' | 'normal_data' | 'none';
  defaultSpecularStrength: number;
  defaultRimStrength: number;
}

export const SHADER_PROFILES: Record<Mod3dShaderProfileId, ShaderProfileDescriptor> = {
  gimi_toon: {
    id: 'gimi_toon',
    label: 'GIMI Toon (LightMap RGBA)',
    supportsToonRamp: true,
    supportsLightMapRgba: true,
    normalChannelRole: 'normal_map',
    defaultSpecularStrength: 0.45,
    defaultRimStrength: 0.35,
  },
  srmi_toon: {
    id: 'srmi_toon',
    label: 'SRMI Toon (LightMap RGBA)',
    supportsToonRamp: true,
    supportsLightMapRgba: true,
    normalChannelRole: 'normal_map',
    defaultSpecularStrength: 0.5,
    defaultRimStrength: 0.3,
  },
  zzmi_packed: {
    id: 'zzmi_packed',
    label: 'ZZMI Packed (MaterialMap B)',
    supportsToonRamp: true,
    supportsLightMapRgba: true,
    normalChannelRole: 'normal_map',
    defaultSpecularStrength: 0.55,
    defaultRimStrength: 0.25,
  },
  wwmi_normal_data: {
    id: 'wwmi_normal_data',
    label: 'WWMI Normal Data RG',
    supportsToonRamp: true,
    supportsLightMapRgba: false,
    normalChannelRole: 'normal_data',
    defaultSpecularStrength: 0.4,
    defaultRimStrength: 0.25,
  },
  generic_unlit: {
    id: 'generic_unlit',
    label: 'Generic Fallback',
    supportsToonRamp: false,
    supportsLightMapRgba: false,
    normalChannelRole: 'none',
    defaultSpecularStrength: 0.15,
    defaultRimStrength: 0.0,
  },
};

export function resolveGameShaderProfileId(
  gameType: number | null | undefined,
): Mod3dShaderProfileId {
  switch (gameType) {
    case 0:
      return 'gimi_toon';
    case 1:
      return 'srmi_toon';
    case 2:
      return 'wwmi_normal_data';
    case 3:
      return 'zzmi_packed';
    default:
      return 'generic_unlit';
  }
}

export function resolveShaderProfile(
  profileId: string | null | undefined,
): ShaderProfileDescriptor {
  if (profileId && profileId in SHADER_PROFILES) {
    return SHADER_PROFILES[profileId as Mod3dShaderProfileId];
  }
  return SHADER_PROFILES.generic_unlit;
}
