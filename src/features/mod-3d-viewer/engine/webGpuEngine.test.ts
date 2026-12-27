import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import * as THREE from 'three';
import { DEFAULT_LIGHTING_CONFIG } from '../model/lightingConfig';
import type { Mod3dScenePayload } from './webGpuEngineTypes';

// Minimal TSL/WebGPU stubs so real `createWebGpuViewport` + real `THREE.BufferGeometry`
// + real `motionController` execute end-to-end in jsdom without a GPU adapter.
function createTslNode(): unknown {
  const fn = (..._args: unknown[]) => createTslNode();
  return new Proxy(fn, {
    get(_target, prop) {
      if (prop === 'value') return new THREE.Vector3();
      if (prop === Symbol.toPrimitive) return () => 0;
      return createTslNode();
    },
  });
}

let capturedScene: THREE.Scene | null = null;
let mockRendererSamples = 0;
const mockSetPixelRatio = vi.fn();
const mockSetSize = vi.fn();

vi.mock('three/webgpu', () => {
  class FakeWebGPURenderer {
    domElement = document.createElement('canvas');
    toneMapping = 0;
    toneMappingExposure = 1;
    samples = mockRendererSamples;
    init = vi.fn().mockResolvedValue(undefined);
    getMaxAnisotropy = vi.fn(() => 16);
    setPixelRatio = mockSetPixelRatio;
    setSize = mockSetSize;
    render = vi.fn((scene: THREE.Scene) => {
      capturedScene = scene;
    });
    dispose = vi.fn();
  }
  class FakeNodeMaterial extends THREE.MeshBasicMaterial {
    roughnessNode: unknown = null;
    metalnessNode: unknown = null;
    emissiveNode: unknown = null;
  }
  return {
    WebGPURenderer: FakeWebGPURenderer,
    MeshBasicNodeMaterial: FakeNodeMaterial,
    MeshStandardNodeMaterial: FakeNodeMaterial,
  };
});

vi.mock('three/tsl', () => ({
  uniform: (initial: unknown) => ({ value: initial, mul: () => createTslNode() }),
  color: () => createTslNode(),
  float: () => createTslNode(),
  vec3: () => createTslNode(),
  vec4: () => createTslNode(),
  texture: () => createTslNode(),
  attribute: () => createTslNode(),
  clamp: () => createTslNode(),
  sqrt: () => createTslNode(),
  max: () => createTslNode(),
  step: () => createTslNode(),
  mix: () => createTslNode(),
  smoothstep: () => createTslNode(),
  abs: () => createTslNode(),
  normalize: () => createTslNode(),
  transformDirection: () => createTslNode(),
  normalMap: () => createTslNode(),
  normalWorld: createTslNode(),
  normalView: createTslNode(),
  normalLocal: createTslNode(),
  positionLocal: createTslNode(),
  positionWorld: createTslNode(),
  positionViewDirection: createTslNode(),
  cameraPosition: createTslNode(),
  cameraViewMatrix: createTslNode(),
}));

import { createWebGpuViewport } from './webGpuEngine';

function makeGimiPayload(): {
  payload: Mod3dScenePayload;
  headInitial: Float32Array;
  faceInitial: Float32Array;
} {
  const headPositions = new Float32Array([
    -0.08, 0.0, 0.0, 0.08, 0.0, 0.0, 0.0, 1.35, 0.06, 0.0, 1.56, 0.05, 0.0, 1.68, 0.0,
  ]);
  const facePositions = new Float32Array([
    0.0, 1.35, 0.06, -0.05, 1.45, 0.07, 0.05, 1.45, 0.07, 0.0, 1.56, 0.05,
  ]);
  const headInitial = new Float32Array(headPositions);
  const faceInitial = new Float32Array(facePositions);

  const payload: Mod3dScenePayload = {
    title: 'ChioriMod',
    profileId: 'gimi_toon',
    previewTextureUrl: null,
    hasEmissionMap: false,
    upAxis: 'y',
    meshes: [
      {
        id: 'ChioriHead',
        label: 'ChioriHead',
        positions: headPositions,
        normals: new Float32Array(headPositions.length),
        uvs: new Float32Array((headPositions.length / 3) * 2),
        indices: new Uint32Array([0, 1, 2, 2, 3, 4]),
        textures: {
          diffuseUrl: 'data:image/png;base64,origHead',
          diffuseRelPath: 'ChioriHeadDiffuse.dds',
          lightMapUrl: 'data:image/png;base64,origLm',
          lightMapRelPath: 'ChioriHeadLightMap.dds',
          normalMapUrl: null,
          emissionMapUrl: null,
        },
      },
      {
        id: 'fbx-face-fill-Chiori-0',
        label: 'Face',
        positions: facePositions,
        normals: new Float32Array(facePositions.length),
        uvs: new Float32Array((facePositions.length / 3) * 2),
        indices: new Uint32Array([0, 1, 2, 1, 2, 3]),
        textures: {
          diffuseUrl: 'data:image/png;base64,origFace',
          diffuseRelPath: 'cachedbaseasset::gimi/Chiori/ChioriFaceHeadDiffuse.dds',
          lightMapUrl: null,
          normalMapUrl: null,
          emissionMapUrl: null,
        },
      },
    ],
  };
  return { payload, headInitial, faceInitial };
}

function findDrawMeshPositions(scene: THREE.Scene, drawIndex: number): Float32Array {
  let found: Float32Array | null = null;
  scene.traverse((obj) => {
    if (obj instanceof THREE.Mesh && obj.userData.drawIndex === drawIndex) {
      const attr = obj.geometry.getAttribute('position') as THREE.BufferAttribute | undefined;
      if (attr) found = new Float32Array(attr.array as Float32Array);
    }
  });
  if (!found) throw new Error(`Draw mesh ${drawIndex} not found in scene`);
  return found;
}

describe('webGpuEngine texture hot-swap & buffer immutability', () => {
  let rafQueue: Array<FrameRequestCallback> = [];
  let nowMs = 0;
  let origRaf: typeof window.requestAnimationFrame;
  let origCaf: typeof window.cancelAnimationFrame;
  let origResizeObserver: typeof globalThis.ResizeObserver | undefined;
  let loadSpy: ReturnType<typeof vi.spyOn>;

  const flushRafFrames = (count: number, stepMs = 32) => {
    for (let i = 0; i < count; i += 1) {
      const pending = rafQueue;
      rafQueue = [];
      nowMs += stepMs;
      for (const cb of pending) cb(nowMs);
    }
  };

  beforeEach(() => {
    capturedScene = null;
    mockRendererSamples = 0;
    mockSetPixelRatio.mockClear();
    mockSetSize.mockClear();
    rafQueue = [];
    nowMs = 100;
    origRaf = window.requestAnimationFrame;
    origCaf = window.cancelAnimationFrame;
    window.requestAnimationFrame = vi.fn((cb: FrameRequestCallback) => {
      rafQueue.push(cb);
      return rafQueue.length;
    });
    window.cancelAnimationFrame = vi.fn();

    origResizeObserver = globalThis.ResizeObserver;
    globalThis.ResizeObserver = class {
      observe() {}
      unobserve() {}
      disconnect() {}
    } as unknown as typeof ResizeObserver;

    loadSpy = vi.spyOn(THREE.TextureLoader.prototype, 'load').mockImplementation((_url, onLoad) => {
      const tex = new THREE.Texture<HTMLImageElement>();
      queueMicrotask(() => onLoad?.(tex));
      return tex;
    });
  });

  afterEach(() => {
    loadSpy.mockRestore();
    window.requestAnimationFrame = origRaf;
    window.cancelAnimationFrame = origCaf;
    if (origResizeObserver) {
      globalThis.ResizeObserver = origResizeObserver;
    }
  });

  it('never mutates cached payload positions in place and causes zero face/head drift across hair preset, sheen, and ombre hot-swaps', async () => {
    const container = document.createElement('div');
    const { payload, headInitial, faceInitial } = makeGimiPayload();

    const handle = await createWebGpuViewport(container, payload, DEFAULT_LIGHTING_CONFIG, {
      qualityTier: 'studio',
    });
    await handle.waitUntilReady();

    handle.setAnimationMode?.('idle');
    flushRafFrames(18, 32);

    // Source payload buffers (shared with loadMod3dScene cache) must remain strictly immutable.
    expect(Array.from(payload.meshes[0]!.positions)).toEqual(Array.from(headInitial));
    expect(Array.from(payload.meshes[1]!.positions)).toEqual(Array.from(faceInitial));

    // Simulate user clicking Hair Preset -> Hair Sheen -> Ombre Start/Fade/Mix sliders (6 texture-only hot-swaps).
    for (let step = 0; step < 6; step += 1) {
      const swapped: Mod3dScenePayload = {
        ...payload,
        meshes: payload.meshes.map((m, idx) =>
          idx === 0
            ? {
                ...m,
                textures: {
                  ...m.textures!,
                  diffuseUrl: `data:image/png;base64,hairPreset_${step}`,
                  lightMapUrl: `data:image/png;base64,hairSheen_${step}`,
                },
              }
            : m,
        ),
      };
      handle.setPayload(swapped);
      await handle.waitUntilReady();
      flushRafFrames(10, 32);
    }

    // Returning to pose mode must restore the exact original rest positions with zero accumulated drift.
    handle.setAnimationMode?.('pose');
    flushRafFrames(3, 32);

    expect(capturedScene).not.toBeNull();
    const restHead = findDrawMeshPositions(capturedScene!, 0);
    const restFace = findDrawMeshPositions(capturedScene!, 1);
    for (let i = 0; i < headInitial.length; i += 1) {
      expect(restHead[i]).toBeCloseTo(headInitial[i]!, 5);
    }
    for (let i = 0; i < faceInitial.length; i += 1) {
      expect(restFace[i]).toBeCloseTo(faceInitial[i]!, 5);
    }

    handle.dispose();
  });

  it('updates genuine body geometry overrides without shifting untouched face mesh', async () => {
    const container = document.createElement('div');
    const { payload, faceInitial } = makeGimiPayload();

    const handle = await createWebGpuViewport(container, payload, DEFAULT_LIGHTING_CONFIG, {
      qualityTier: 'studio',
    });
    await handle.waitUntilReady();
    handle.setAnimationMode?.('idle');
    flushRafFrames(12, 32);

    const deformedHead = new Float32Array(payload.meshes[0]!.positions);
    deformedHead[2 * 3 + 2] = 0.14; // genuine new Float32Array override

    handle.setPayload({
      ...payload,
      meshes: [
        { ...payload.meshes[0]!, positions: deformedHead },
        payload.meshes[1]!, // untouched face keeps same Float32Array reference
      ],
    });
    flushRafFrames(6, 32);

    handle.setAnimationMode?.('pose');
    flushRafFrames(3, 32);

    const restHead = findDrawMeshPositions(capturedScene!, 0);
    const restFace = findDrawMeshPositions(capturedScene!, 1);
    expect(restHead[2 * 3 + 2]).toBeCloseTo(0.14, 5);
    for (let i = 0; i < faceInitial.length; i += 1) {
      expect(restFace[i]).toBeCloseTo(faceInitial[i]!, 5);
    }

    handle.dispose();
  });

  it('disposes orphaned GPU textures on setPayload texture hot-swap while keeping untouched textures alive', async () => {
    const container = document.createElement('div');
    const { payload } = makeGimiPayload();
    const createdByUrl = new Map<string, THREE.Texture>();
    const disposeSpy = vi.spyOn(THREE.Texture.prototype, 'dispose');

    loadSpy.mockImplementation((url: string, onLoad?: (tex: THREE.Texture) => void) => {
      const tex = new THREE.Texture<HTMLImageElement>();
      createdByUrl.set(String(url), tex);
      queueMicrotask(() => onLoad?.(tex));
      return tex;
    });

    const handle = await createWebGpuViewport(container, payload, DEFAULT_LIGHTING_CONFIG, {
      qualityTier: 'studio',
    });
    await handle.waitUntilReady();

    const origHeadDiffuse = createdByUrl.get('data:image/png;base64,origHead')!;
    const origHeadLm = createdByUrl.get('data:image/png;base64,origLm')!;
    const origFaceDiffuse = createdByUrl.get('data:image/png;base64,origFace')!;
    expect(origHeadDiffuse).toBeDefined();
    expect(origHeadLm).toBeDefined();
    expect(origFaceDiffuse).toBeDefined();
    disposeSpy.mockClear();

    const swapped: Mod3dScenePayload = {
      ...payload,
      meshes: [
        {
          ...payload.meshes[0]!,
          textures: {
            ...payload.meshes[0]!.textures!,
            diffuseUrl: 'data:image/png;base64,newHead',
            lightMapUrl: 'data:image/png;base64,newLm',
          },
        },
        payload.meshes[1]!,
      ],
    };
    handle.setPayload(swapped);
    await handle.waitUntilReady();

    const disposedInstances = disposeSpy.mock.contexts;
    expect(disposedInstances).toContain(origHeadDiffuse);
    expect(disposedInstances).toContain(origHeadLm);
    expect(disposedInstances).not.toContain(origFaceDiffuse);

    disposeSpy.mockRestore();
    handle.dispose();
  });

  it('invalidates cached MeshBVH boundsTree on position updates and uses live raycast during active motion', async () => {
    const container = document.createElement('div');
    const { payload } = makeGimiPayload();

    const handle = await createWebGpuViewport(container, payload, DEFAULT_LIGHTING_CONFIG, {
      qualityTier: 'studio',
    });
    await handle.waitUntilReady();
    flushRafFrames(2, 16);

    const canvas = container.querySelector('canvas')!;
    vi.spyOn(canvas, 'getBoundingClientRect').mockReturnValue({
      left: 0,
      top: 0,
      width: 400,
      height: 400,
      right: 400,
      bottom: 400,
      x: 0,
      y: 0,
      toJSON: () => ({}),
    });

    // First pick builds boundsTree on draw mesh geometry.
    handle.pickMeshAtClientPoint?.(200, 200);
    let draw0Geo: (THREE.BufferGeometry & { boundsTree?: unknown }) | null = null;
    capturedScene!.traverse((obj) => {
      if (obj instanceof THREE.Mesh && obj.userData.drawIndex === 0) {
        draw0Geo = obj.geometry as THREE.BufferGeometry & { boundsTree?: unknown };
      }
    });
    expect(draw0Geo).not.toBeNull();
    expect(draw0Geo!.boundsTree).toBeDefined();

    // Updating positions via setPayload must invalidate the stale boundsTree.
    const deformedHead = new Float32Array(payload.meshes[0]!.positions);
    deformedHead[2 * 3 + 2] = 0.2;
    handle.setPayload({
      ...payload,
      meshes: [{ ...payload.meshes[0]!, positions: deformedHead }, payload.meshes[1]!],
    });
    expect(draw0Geo!.boundsTree).toBeUndefined();

    // During active idle motion, pickMeshAtClientPoint should use standard mesh.raycast instead of building a stale rest BVH.
    const raycastSpy = vi.spyOn(THREE.Mesh.prototype, 'raycast');
    handle.setAnimationMode?.('idle');
    flushRafFrames(5, 32);
    handle.pickMeshAtClientPoint?.(200, 200);
    expect(raycastSpy).toHaveBeenCalled();
    expect(draw0Geo!.boundsTree).toBeUndefined();

    raycastSpy.mockRestore();
    handle.dispose();
  });

  it('resumes render loop on visibilitychange when motionController is active without autoRotate', async () => {
    const container = document.createElement('div');
    const { payload } = makeGimiPayload();

    const handle = await createWebGpuViewport(container, payload, DEFAULT_LIGHTING_CONFIG, {
      qualityTier: 'studio',
    });
    await handle.waitUntilReady();

    handle.setAnimationMode?.('idle');
    flushRafFrames(2, 16);

    // Simulate tab hidden: pending rAF bails out without rescheduling.
    Object.defineProperty(document, 'hidden', { configurable: true, value: true });
    flushRafFrames(1, 16);
    expect(rafQueue.length).toBe(0);

    // Simulate tab visible again: idle motion must reschedule rAF even though autoRotate is false.
    Object.defineProperty(document, 'hidden', { configurable: true, value: false });
    document.dispatchEvent(new Event('visibilitychange'));
    expect(rafQueue.length).toBeGreaterThan(0);

    handle.dispose();
  });

  it('cancels pending requestAnimationFrame in detachFromContainer', async () => {
    const container = document.createElement('div');
    const { payload } = makeGimiPayload();

    const handle = await createWebGpuViewport(container, payload, DEFAULT_LIGHTING_CONFIG, {
      qualityTier: 'card',
    });
    await handle.waitUntilReady();

    // Trigger a pending rAF without flushing it.
    handle.resetView();
    expect(rafQueue.length).toBeGreaterThan(0);

    const cafMock = window.cancelAnimationFrame as ReturnType<typeof vi.fn>;
    cafMock.mockClear();
    handle.detachFromContainer();
    expect(cafMock).toHaveBeenCalledTimes(1);

    handle.dispose();
  });

  it('supersamples studio viewport when MSAA is disabled and configures trilinear anisotropic textures', async () => {
    const container = document.createElement('div');
    const { payload } = makeGimiPayload();
    const createdTextures: THREE.Texture[] = [];
    loadSpy.mockImplementation((_url: string, onLoad?: (tex: THREE.Texture) => void) => {
      const tex = new THREE.Texture<HTMLImageElement>();
      createdTextures.push(tex);
      queueMicrotask(() => onLoad?.(tex));
      return tex;
    });

    // Case 1: WebGPU compatibilityMode (samples === 0) on 1x DPI -> enforces 2x SSAA + 16x anisotropy.
    mockRendererSamples = 0;
    const origDpr = window.devicePixelRatio;
    Object.defineProperty(window, 'devicePixelRatio', { configurable: true, value: 1 });
    try {
      const studioHandle = await createWebGpuViewport(container, payload, DEFAULT_LIGHTING_CONFIG, {
        qualityTier: 'studio',
      });
      await studioHandle.waitUntilReady();

      expect(mockSetPixelRatio).toHaveBeenLastCalledWith(2);
      expect(mockSetSize).toHaveBeenLastCalledWith(240, 240, false);
      expect(createdTextures.length).toBeGreaterThan(0);
      for (const tex of createdTextures) {
        expect(tex.anisotropy).toBe(16);
        expect(tex.generateMipmaps).toBe(true);
        expect(tex.minFilter).toBe(THREE.LinearMipmapLinearFilter);
        expect(tex.magFilter).toBe(THREE.LinearFilter);
      }
      studioHandle.dispose();

      // Case 2: Hardware 4x MSAA active on 1x DPI -> enforces 1.5x Studio DPR.
      mockRendererSamples = 4;
      const msaaHandle = await createWebGpuViewport(container, payload, DEFAULT_LIGHTING_CONFIG, {
        qualityTier: 'studio',
      });
      await msaaHandle.waitUntilReady();
      expect(mockSetPixelRatio).toHaveBeenLastCalledWith(1.5);
      msaaHandle.dispose();

      // Case 3: Card tier stays lightweight (1x on 1x DPI, 4x anisotropy).
      createdTextures.length = 0;
      const cardHandle = await createWebGpuViewport(container, payload, DEFAULT_LIGHTING_CONFIG, {
        qualityTier: 'card',
      });
      await cardHandle.waitUntilReady();
      expect(mockSetPixelRatio).toHaveBeenLastCalledWith(1);
      for (const tex of createdTextures) {
        expect(tex.anisotropy).toBe(4);
      }
      cardHandle.dispose();
    } finally {
      Object.defineProperty(window, 'devicePixelRatio', { configurable: true, value: origDpr });
    }
  });
});
