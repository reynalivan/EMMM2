export { LightingStudioModal } from './components/LightingStudioModal';
export { useWebGpuAvailability } from './hooks/useWebGpuAvailability';
export { loadPersistedLightingConfig, type Mod3dLightingConfig } from './model/lightingConfig';
export { resolveGameShaderProfileId } from './model/shaderProfiles';
export { useMod3dScene } from './hooks/useMod3dScene';
export { LiveMod3dViewport } from './components/LiveMod3dViewport';
export { disposePooledCardViewport } from './components/SharedWebGpuViewport';
export {
  BatchCoverGeneratorModal,
  type BatchCoverGeneratorModalProps,
  type CoverModTarget,
} from './components/BatchCoverGeneratorModal';
export { invalidateMod3dSceneCache } from './engine/loadMod3dScene';
export { preloadWebGpuEngine } from './engine/webGpuEngine';
export { parseConstantBufferPoseMatrices, type PoseMatrixOptions } from './engine/poseBufferParser';
