import type { ModEntityKind } from '@/shared/api/tauri/bindings.gen';
import type { Mod3dToggleOption } from '@/shared/api/tauri/bindings';
import type { Mod3dLightingConfig } from '../model/lightingConfig';
import type { Mod3dShaderProfileId } from '../model/shaderProfiles';
import type { HeadAnchorLike } from './headFrame';

export interface Mod3dTextureSetUrls {
  diffuseUrl: string | null;
  diffuseRelPath?: string | null;
  lightMapUrl: string | null;
  lightMapRelPath?: string | null;
  normalMapUrl: string | null;
  normalMapRelPath?: string | null;
  emissionMapUrl: string | null;
}

export interface ParsedMeshInput {
  id?: string;
  label?: string;
  vertexBufferRelPath?: string | null;
  positions: Float32Array;
  normals: Float32Array | null;
  uvs: Float32Array | null;
  colors?: Float32Array | null;
  outlineWeights?: Float32Array | null;
  indices: Uint16Array | Uint32Array;
  condition?: string | null;
  textures?: Mod3dTextureSetUrls;
}

export interface MeshGeometryOverride {
  positions: Float32Array;
  normals: Float32Array | null;
}

export interface Mod3dPickedMesh {
  id: string;
  label: string;
  lightMapRelPath: string | null;
  diffuseRelPath: string | null;
  vertexBufferRelPath: string | null;
  uv?: { u: number; v: number } | null;
}

export type Mod3dCameraPreset = 'front' | 'back' | 'side' | 'portrait';
export type Mod3dQualityTier = 'card' | 'studio';
export type Mod3dAnimationMode = 'pose' | 'idle' | 'head_turn';

export interface WebGpuViewportOptions {
  qualityTier?: Mod3dQualityTier;
}

export interface Mod3dScenePayload {
  title: string;
  profileId: Mod3dShaderProfileId;
  previewTextureUrl: string | null;
  meshes: ParsedMeshInput[];
  toggles?: Mod3dToggleOption[];
  hasEmissionMap: boolean;
  hasFaceOrTextureOverrideOnly?: boolean;
  faceSource?: 'none' | 'mod' | 'fbx' | 'base_asset';
  fallbackFaceFbxPath?: string | null;
  lightMapUrl?: string | null;
  normalMapUrl?: string | null;
  emissionMapUrl?: string | null;
  upAxis?: 'y' | 'z';
  reconstructNormalZ?: boolean;
  entityKind?: ModEntityKind | null;
  headAnchor?: HeadAnchorLike | null;
}

export interface WebGpuViewportHandle {
  updateLighting: (config: Mod3dLightingConfig) => void;
  setPayload: (payload: Mod3dScenePayload) => void;
  setHiddenDrawIds: (hiddenIds: ReadonlySet<string>) => void;
  setCameraPreset: (preset: Mod3dCameraPreset) => void;
  setAutoRotate: (enabled: boolean) => void;
  setAnimationMode?: (mode: Mod3dAnimationMode) => void;
  setJiggleIntensity?: (intensity: number) => void;
  triggerJiggleImpulse?: (strength?: number) => void;
  exportGlbBytes?: () => Promise<Uint8Array | null>;
  recordShowcaseWebm?: (
    kind: 'turntable' | 'head_turn',
    options?: { onProgress?: (progress: number) => void; signal?: AbortSignal },
  ) => Promise<Uint8Array>;
  fitToVisible: () => void;
  resetView: () => void;
  attachToContainer: (nextContainer: HTMLElement) => void;
  detachFromContainer: () => void;
  waitUntilReady: () => Promise<void>;
  captureSnapshotBase64: () => Promise<string | null>;
  pickMeshAtClientPoint?: (clientX: number, clientY: number) => Mod3dPickedMesh | null;
  dispose: () => void;
}

export interface DrawNodeGroup {
  id: string;
  texKey: string;
  isFace: boolean;
  surface: { visible: boolean; material: unknown; geometry?: unknown };
  wireOverlay: { visible: boolean };
  outline?: { visible: boolean };
  sourcePositions?: Float32Array;
  sourceNormals?: Float32Array | null;
}

export interface LoadedTexRecord {
  diffuseMap: unknown;
  lightMap: unknown;
  normalMap: unknown;
  emissionMap: unknown;
}
