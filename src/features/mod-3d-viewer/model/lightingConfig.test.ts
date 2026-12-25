import { describe, expect, it } from 'vitest';
import {
  applyLightingPreset,
  DEFAULT_LIGHTING_CONFIG,
  keyLightDirectionVector,
  sanitizeLightingConfig,
  type Mod3dLightingConfig,
} from './lightingConfig';
import { resolveGameShaderProfileId, resolveShaderProfile } from './shaderProfiles';

describe('lightingConfig', () => {
  it('clamps out-of-range numeric lighting values safely', () => {
    const result = sanitizeLightingConfig({
      keyLightIntensity: 99,
      keyLightAzimuthDeg: -999,
      keyLightElevationDeg: 2,
    });
    expect(result.keyLightIntensity).toBe(1.5);
    expect(result.keyLightAzimuthDeg).toBe(-180);
    expect(result.keyLightElevationDeg).toBe(5);
  });

  it('produces a unit-length key light direction vector', () => {
    const [x, y, z] = keyLightDirectionVector(DEFAULT_LIGHTING_CONFIG);
    expect(Math.hypot(x, y, z)).toBeCloseTo(1, 5);
  });

  it('applies environment preset defaults while keeping surface toggles', () => {
    const updated = applyLightingPreset(
      { ...DEFAULT_LIGHTING_CONFIG, wireframe: true, wireframeMode: 'wireframe' },
      'sunset',
    );
    expect(updated.preset).toBe('sunset');
    expect(updated.keyLightElevationDeg).toBe(14);
    expect(updated.wireframe).toBe(true);
    expect(updated.wireframeMode).toBe('wireframe');
  });

  it('migrates legacy preset and wireframe boolean while preserving toggles', () => {
    const migrated = sanitizeLightingConfig({
      preset: 'default' as unknown as Mod3dLightingConfig['preset'],
      wireframe: true,
      recomputeNormals: true,
      doubleSided: false,
    });
    expect(migrated.preset).toBe('studio');
    expect(migrated.wireframeMode).toBe('wireframe');
    expect(migrated.recomputeNormals).toBe(true);
    expect(migrated.doubleSided).toBe(false);
    expect(DEFAULT_LIGHTING_CONFIG.doubleSided).toBe(true);
    expect(DEFAULT_LIGHTING_CONFIG.glossyMaterials).toBe(false);
  });

  it('falls back to generic_unlit for unknown shader profile ids', () => {
    expect(resolveShaderProfile('gimi_toon').supportsLightMapRgba).toBe(true);
    expect(resolveShaderProfile('unknown_game').id).toBe('generic_unlit');
    expect(resolveGameShaderProfileId(0)).toBe('gimi_toon');
    expect(resolveGameShaderProfileId(1)).toBe('srmi_toon');
    expect(resolveGameShaderProfileId(2)).toBe('wwmi_normal_data');
    expect(resolveGameShaderProfileId(3)).toBe('zzmi_packed');
    expect(resolveGameShaderProfileId(99)).toBe('generic_unlit');
  });
});
