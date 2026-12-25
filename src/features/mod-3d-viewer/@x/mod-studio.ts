export { LiveMod3dViewport } from '../components/LiveMod3dViewport';
export { invalidateMod3dSceneCache } from '../engine/loadMod3dScene';
export type {
  MeshGeometryOverride,
  Mod3dAnimationMode,
  Mod3dPickedMesh,
  WebGpuViewportHandle,
} from '../engine/webGpuEngineTypes';
export {
  LIGHTING_PRESET_IDS,
  loadPersistedLightingConfig,
  type LightingPresetId,
  type Mod3dLightingConfig,
} from '../model/lightingConfig';
export { resolveGameShaderProfileId } from '../model/shaderProfiles';
