import type { Mod3dLightingConfig } from '../model/lightingConfig';
import { keyLightDirectionVector, LIGHTING_PRESETS } from '../model/lightingConfig';
import { resolveShaderProfile } from '../model/shaderProfiles';
import {
  buildSurfaceMaterial,
  createAnimeOutlineMaterial,
  createKeyLightHandleTexture,
  createToonGradientMap,
  createTslLightingUniforms,
} from './webGpuMaterials';
import {
  DEFAULT_DISTANCE,
  DEFAULT_PITCH,
  DEFAULT_TARGET_Y,
  DEFAULT_YAW,
  bindOrbitPointerControls,
  encodeCanvasWebpBase64,
  resolveMeshTexSet,
  runWithConcurrency,
  texSetKey,
} from './webGpuEngineHelpers';
import { createMotionController, type MotionMeshEntry } from './motionController';
import {
  computePortraitCropBounds,
  estimateHeadFrame,
  estimateHeadFrameFromAnchor,
} from './headFrame';
import { computeCanonicalAabb } from './meshMath';
import type {
  DrawNodeGroup,
  LoadedTexRecord,
  Mod3dAnimationMode,
  Mod3dCameraPreset,
  Mod3dQualityTier,
  Mod3dScenePayload,
  Mod3dTextureSetUrls,
  ParsedMeshInput,
  WebGpuViewportHandle,
  WebGpuViewportOptions,
} from './webGpuEngineTypes';

const NON_HUMANOID_KINDS = new Set([
  'weapon_only',
  'partner_or_summon',
  'creature_or_centaur',
  'prop_or_accessory',
  'lod_companion',
  'texture_override_only',
]);

function isHumanoidLikeEntity(kind: Mod3dScenePayload['entityKind']): boolean {
  return !kind || !NON_HUMANOID_KINDS.has(kind);
}

const EXPORT_EXCLUDE_NAMES = new Set([
  '__emmm_skull_proxy__',
  '__emmm_wire_overlay__',
  '__emmm_outline_group__',
  '__emmm_floor_disc__',
  '__emmm_light_handle__',
]);

export type {
  Mod3dAnimationMode,
  Mod3dCameraPreset,
  Mod3dQualityTier,
  Mod3dScenePayload,
  Mod3dTextureSetUrls,
  ParsedMeshInput,
  WebGpuViewportHandle,
  WebGpuViewportOptions,
};

let cachedThreeModules: Promise<
  [
    typeof import('three'),
    typeof import('three/webgpu'),
    typeof import('three/tsl'),
    typeof import('three-mesh-bvh'),
  ]
> | null = null;

function loadThreeModules() {
  if (!cachedThreeModules) {
    cachedThreeModules = Promise.all([
      import('three'),
      import('three/webgpu'),
      import('three/tsl'),
      import('three-mesh-bvh'),
    ]);
  }
  return cachedThreeModules;
}

/**
 * Pre-warms lazy Three.js WebGPU/TSL chunks (e.g. on entering cards3d view or hovering 3D Studio).
 */
export function preloadWebGpuEngine(): void {
  void loadThreeModules().catch(() => {
    cachedThreeModules = null;
  });
}

/**
 * Lazily loads Three.js WebGPU + TSL so the main app bundle pays 0 KB when
 * users stay in 2D Grid / Compact / List modes.
 */
export async function createWebGpuViewport(
  container: HTMLElement,
  initialPayload: Mod3dScenePayload,
  initialConfig: Mod3dLightingConfig,
  options: WebGpuViewportOptions = {},
): Promise<WebGpuViewportHandle> {
  const [THREE, WEBGPU, TSL, BVH] = await loadThreeModules();
  type BvhBufferGeometry = import('three').BufferGeometry<
    import('three').NormalBufferAttributes
  > & {
    boundsTree?: InstanceType<typeof BVH.MeshBVH>;
  };
  type BvhRaycaster = InstanceType<typeof THREE.Raycaster> & {
    firstHitOnly?: boolean;
  };
  const isCardTier = options.qualityTier === 'card';

  const width = Math.max(container.clientWidth, 240);
  const height = Math.max(container.clientHeight, 240);

  const renderer = new WEBGPU.WebGPURenderer({
    antialias: !isCardTier,
    alpha: true,
    ...(isCardTier ? {} : { powerPreference: 'high-performance' as const }),
  });
  const computeTargetPixelRatio = (cssW: number, cssH: number): number => {
    const rawDpr = window.devicePixelRatio || 1;
    if (isCardTier) {
      return Math.min(Math.max(rawDpr, 1), 1.5);
    }
    const activeSamples =
      typeof (renderer as { samples?: unknown }).samples === 'number'
        ? (renderer as { samples: number }).samples
        : 0;
    // Studio tier: enforce >=2x SSAA when the backend disabled MSAA (e.g. WebGPU compatibilityMode),
    // and >=1.5x supersampling even with 4x MSAA so thin outlines, alpha-cutout lashes, and 100% DPI
    // displays render razor sharp.
    const minStudioDpr = activeSamples >= 2 ? 1.5 : 2;
    let desired = Math.min(Math.max(rawDpr, minStudioDpr), 2.5);
    // Keep drawing buffer within a safe 4K GPU texture budget (<= 3840px on longest edge).
    const maxEdge = Math.max(cssW, cssH, 1);
    if (maxEdge * desired > 3840) {
      desired = Math.max(1, 3840 / maxEdge);
    }
    return desired;
  };
  renderer.setPixelRatio(computeTargetPixelRatio(width, height));
  renderer.setSize(width, height, false);
  renderer.toneMapping = THREE.NeutralToneMapping;
  renderer.toneMappingExposure = 1.08;
  await renderer.init();

  // Re-sync DPR after init() because WebGPUBackend may clamp `renderer.samples = 0` in
  // compatibilityMode, and query actual hardware anisotropy limit once the backend is ready.
  const maxAnisotropy =
    typeof (renderer as { getMaxAnisotropy?: unknown }).getMaxAnisotropy === 'function'
      ? Math.max(1, (renderer as { getMaxAnisotropy: () => number }).getMaxAnisotropy())
      : 1;
  const textureAnisotropy = isCardTier ? Math.min(maxAnisotropy, 4) : Math.min(maxAnisotropy, 16);

  container.innerHTML = '';
  container.appendChild(renderer.domElement);
  renderer.domElement.style.width = '100%';
  renderer.domElement.style.height = '100%';
  renderer.domElement.style.display = 'block';

  const scene = new THREE.Scene();
  const camera = new THREE.PerspectiveCamera(36, width / height, 0.05, 100);
  const syncRendererSize = (nextW: number, nextH: number) => {
    const safeW = Math.max(1, nextW);
    const safeH = Math.max(1, nextH);
    camera.aspect = safeW / safeH;
    camera.updateProjectionMatrix();
    renderer.setPixelRatio(computeTargetPixelRatio(safeW, safeH));
    renderer.setSize(safeW, safeH, false);
  };
  syncRendererSize(Math.max(container.clientWidth, 240), Math.max(container.clientHeight, 240));

  const ambientLight = new THREE.HemisphereLight(0xb9c6db, 0x3b3648, 0.9);
  const keyLight = new THREE.DirectionalLight(0xfff7eb, 1.05);
  const fillLight = new THREE.DirectionalLight(0xdce8ff, 0.55);
  fillLight.position.set(-2.5, 1.4, 2.5);
  const rimLight = new THREE.DirectionalLight(0xdbe8ff, 0.45);
  rimLight.position.set(0.8, 1.5, -2.5);
  scene.add(ambientLight, keyLight, fillLight, rimLight);

  // Subtle depth-tested key light indicator sprite (inspired by mod_viewer's key-light-controller.js).
  const lightHandleTex = createKeyLightHandleTexture(THREE);
  const lightHandle = new THREE.Sprite(
    new THREE.SpriteMaterial({
      map: lightHandleTex,
      transparent: true,
      depthTest: true,
      depthWrite: false,
    }),
  );
  lightHandle.scale.set(0.32, 0.32, 1);
  scene.add(lightHandle);

  // Shared live TSL uniforms (slider adjustments mutate values with zero shader rebuild).
  const initialPalette = LIGHTING_PRESETS[initialConfig.preset];
  const initLightDir = keyLightDirectionVector(initialConfig);
  const tslUniforms = createTslLightingUniforms(
    THREE,
    TSL,
    initialConfig,
    initLightDir,
    initialPalette,
  );
  const {
    uEmissionStrength,
    uGlossy,
    uKeyLightDir,
    uKeyLightColor,
    uKeyLightIntensity,
    uShadowTintColor,
    uFillLightDir,
    uFillLightColor,
    uFillIntensity,
    uRimLightColor,
    uRimStrength,
    uOutlineWidth,
  } = tslUniforms;

  // Subtle circular reference floor disc (hidden automatically during card snapshot capture).
  const floorGeo = new THREE.CircleGeometry(1.15, 96);
  const floorMat = new THREE.MeshBasicMaterial({
    color: 0xffffff,
    transparent: true,
    opacity: 0.06,
    depthWrite: false,
  });
  const floorDisc = new THREE.Mesh(floorGeo, floorMat);
  floorDisc.name = '__emmm_floor_disc__';
  floorDisc.rotation.x = -Math.PI / 2;
  floorDisc.position.y = 0.01;
  scene.add(floorDisc);

  const rootGroup = new THREE.Group();
  scene.add(rootGroup);

  const modelGroup = new THREE.Group();
  const wireOverlayGroup = new THREE.Group();
  wireOverlayGroup.name = '__emmm_wire_overlay__';
  const outlineGroup = new THREE.Group();
  outlineGroup.name = '__emmm_outline_group__';
  const skullProxyGeo = new THREE.IcosahedronGeometry(1, 3);
  const skullProxyMat = new THREE.MeshStandardMaterial({
    color: 0x8f96a3,
    roughness: 0.92,
    metalness: 0.0,
  });
  const skullProxyMesh = new THREE.Mesh(skullProxyGeo, skullProxyMat);
  skullProxyMesh.name = '__emmm_skull_proxy__';
  skullProxyMesh.visible = false;
  rootGroup.add(modelGroup, wireOverlayGroup, outlineGroup, skullProxyMesh);

  let currentConfig = initialConfig;
  let currentPayload = initialPayload;
  let hiddenDrawIds: ReadonlySet<string> = new Set();
  let drawNodes: DrawNodeGroup[] = [];
  let buildGeneration = 0;
  let currentBuildReady: Promise<void> = Promise.resolve();
  let disposed = false;
  let rafId: number | null = null;
  let yaw = DEFAULT_YAW;
  let pitch = DEFAULT_PITCH;
  let distance = DEFAULT_DISTANCE;
  let targetYaw = DEFAULT_YAW;
  let targetPitch = DEFAULT_PITCH;
  let targetDistance = DEFAULT_DISTANCE;
  let autoRotate = false;
  let lastFrameMs = 0;
  let cachedPortraitFraming: {
    targetY: number;
    targetX: number;
    targetZ: number;
    distance: number;
  } | null = null;
  const motionController = !isCardTier ? createMotionController() : null;
  let motionMeshEntries: MotionMeshEntry[] = [];
  const panTarget = new THREE.Vector3(0, DEFAULT_TARGET_Y, 0);
  const desiredPanTarget = new THREE.Vector3(0, DEFAULT_TARGET_Y, 0);
  let dragMode: 'none' | 'orbit' | 'pan' = 'none';
  const loadedTextures: Array<{ dispose: () => void }> = [];
  let activeGradientMap: { dispose: () => void } | null = null;
  const loadedTexSets = new Map<string, LoadedTexRecord>();
  const managedGeometries: Array<{ dispose: () => void }> = [];
  const managedMaterials: Array<{ dispose: () => void; userData?: Record<string, unknown> }> = [];
  let cachedSurfaceMaterials: Array<{ dispose: () => void; userData?: Record<string, unknown> }> =
    [];
  let activeWireOverlayMat: { dispose: () => void; userData?: Record<string, unknown> } | null =
    null;
  let activeSurfaceFactory:
    | ((
        config: Mod3dLightingConfig,
        diffuseMap: InstanceType<typeof THREE.Texture> | null,
        lightMap: InstanceType<typeof THREE.Texture> | null,
        normalMap: InstanceType<typeof THREE.Texture> | null,
        emissionMap: InstanceType<typeof THREE.Texture> | null,
        isFace?: boolean,
      ) => InstanceType<typeof THREE.Material>)
    | null = null;
  const textureLoader = new THREE.TextureLoader();

  const clearModel = () => {
    while (modelGroup.children.length > 0) {
      modelGroup.remove(modelGroup.children[0]);
    }
    while (wireOverlayGroup.children.length > 0) {
      wireOverlayGroup.remove(wireOverlayGroup.children[0]);
    }
    while (outlineGroup.children.length > 0) {
      outlineGroup.remove(outlineGroup.children[0]);
    }
    // Reset root & axis transforms so consecutive builds never compound scale/rotation/offset.
    rootGroup.scale.set(1, 1, 1);
    rootGroup.position.set(0, 0, 0);
    rootGroup.rotation.set(0, 0, 0);
    modelGroup.rotation.set(0, 0, 0);
    wireOverlayGroup.rotation.set(0, 0, 0);
    outlineGroup.rotation.set(0, 0, 0);
    drawNodes = [];
    motionMeshEntries = [];
    motionController?.attachMeshes([]);
    activeSurfaceFactory = null;
    cachedSurfaceMaterials = [];
    loadedTexSets.clear();
    activeGradientMap = null;
    activeWireOverlayMat = null;

    for (const geo of managedGeometries) {
      const bvhGeo = geo as BvhBufferGeometry;
      if (bvhGeo.boundsTree) {
        bvhGeo.boundsTree = undefined;
      }
      geo.dispose();
    }
    managedGeometries.length = 0;
    for (const mat of managedMaterials) mat.dispose();
    managedMaterials.length = 0;
    for (const tex of loadedTextures) tex.dispose();
    loadedTextures.length = 0;
  };

  const snapCameraToTargets = () => {
    yaw = targetYaw;
    pitch = targetPitch;
    distance = targetDistance;
    panTarget.copy(desiredPanTarget);
  };

  const fitToVisibleBounds = () => {
    if (drawNodes.length === 0) return;
    rootGroup.scale.set(1, 1, 1);
    rootGroup.position.set(0, 0, 0);
    rootGroup.updateMatrixWorld(true);

    const box = new THREE.Box3();
    let anyVisible = false;
    for (const node of drawNodes) {
      if (node.surface.visible) {
        box.expandByObject(node.surface as unknown as InstanceType<typeof THREE.Object3D>);
        anyVisible = true;
      }
    }
    if (!anyVisible) {
      box.setFromObject(rootGroup);
    }
    if (box.isEmpty()) return;

    const size = box.getSize(new THREE.Vector3());
    const maxDim = Math.max(size.x, size.y, size.z, 0.5);
    const scale = 1.65 / maxDim;
    rootGroup.scale.setScalar(scale);
    uOutlineWidth.value = 0.0026 / Math.max(scale, 0.01);
    rootGroup.updateMatrixWorld(true);

    const scaledBox = new THREE.Box3();
    if (anyVisible) {
      for (const node of drawNodes) {
        if (node.surface.visible) {
          scaledBox.expandByObject(node.surface as unknown as InstanceType<typeof THREE.Object3D>);
        }
      }
    } else {
      scaledBox.setFromObject(rootGroup);
    }
    const centered = scaledBox.getCenter(new THREE.Vector3());
    rootGroup.position.set(-centered.x, DEFAULT_TARGET_Y - centered.y, -centered.z);
  };

  const renderOnce = () => {
    if (disposed) return;
    const clampedPitch = Math.max(-1.1, Math.min(1.1, pitch));
    camera.position.set(
      panTarget.x + Math.sin(yaw) * Math.cos(clampedPitch) * distance,
      panTarget.y + Math.sin(clampedPitch) * distance,
      panTarget.z + Math.cos(yaw) * Math.cos(clampedPitch) * distance,
    );
    camera.lookAt(panTarget);
    renderer.render(scene, camera);
  };

  const scheduleRender = () => {
    if (disposed || rafId !== null || document.hidden) return;
    rafId = requestAnimationFrame((nowMs) => {
      rafId = null;
      if (disposed || document.hidden) {
        lastFrameMs = 0;
        return;
      }
      const dt = lastFrameMs > 0 ? Math.min(0.1, (nowMs - lastFrameMs) / 1000) : 0.016;
      lastFrameMs = nowMs;

      if (autoRotate && dragMode === 'none') {
        targetYaw += dt * 0.65;
      }

      const damping = 1 - Math.exp(-14 * dt);
      yaw += (targetYaw - yaw) * damping;
      pitch += (targetPitch - pitch) * damping;
      distance += (targetDistance - distance) * damping;
      panTarget.lerp(desiredPanTarget, damping);

      const unsettled =
        Math.abs(targetYaw - yaw) > 1e-4 ||
        Math.abs(targetPitch - pitch) > 1e-4 ||
        Math.abs(targetDistance - distance) > 1e-4 ||
        panTarget.distanceToSquared(desiredPanTarget) > 1e-7;

      if (!unsettled) {
        snapCameraToTargets();
      }

      const motionMoved = motionController ? motionController.step(dt, hiddenDrawIds) : false;
      const motionActive = motionController ? motionController.isActive() : false;

      renderOnce();
      if ((autoRotate || unsettled || motionActive || motionMoved) && !disposed) {
        scheduleRender();
      } else {
        lastFrameMs = 0;
      }
    });
  };

  const syncDrawVisibility = () => {
    const showOverlay = currentConfig.wireframeMode === 'overlay';
    const showOutline =
      !isCardTier && currentConfig.toonShadows && currentConfig.wireframeMode !== 'wireframe';
    for (const node of drawNodes) {
      const visible = !hiddenDrawIds.has(node.id);
      node.surface.visible = visible;
      node.wireOverlay.visible = visible && showOverlay;
      if (node.outline) {
        node.outline.visible = visible && showOutline;
      }
    }
    wireOverlayGroup.visible = showOverlay;
    outlineGroup.visible = showOutline;
  };

  const buildToonGradientMap = (softness: number, threshold: number) => {
    const tex = createToonGradientMap(THREE, softness, threshold);
    loadedTextures.push(tex);
    return tex;
  };

  const applyLightingToScene = (config: Mod3dLightingConfig) => {
    const palette = LIGHTING_PRESETS[config.preset];
    const profile = resolveShaderProfile(currentPayload.profileId);

    scene.background = new THREE.Color(palette.backgroundHex);
    ambientLight.color.set(palette.ambientColorHex);
    ambientLight.intensity = palette.ambientIntensity * 1.1;
    keyLight.color.set(palette.keyColorHex);
    keyLight.intensity = config.keyLightIntensity * 1.45;
    const [dx, dy, dz] = keyLightDirectionVector(config);
    uKeyLightDir.value.set(dx, dy, dz).normalize();
    uKeyLightColor.value.set(palette.keyColorHex);
    uKeyLightIntensity.value = config.keyLightIntensity;
    uShadowTintColor.value.set(palette.shadowTintHex);
    uFillLightDir.value.set(-dx, Math.max(0.25, 0.85 - dy * 0.5), -dz * 0.6 + 0.65).normalize();
    uFillLightColor.value.set(palette.fillColorHex);
    uFillIntensity.value = palette.ambientIntensity;
    uRimLightColor.value.set(palette.rimColorHex);
    const glossyLevel = config.glossyIntensity ?? (config.glossyMaterials ? 1.0 : 0.0);
    uRimStrength.value = profile.defaultRimStrength * (0.5 + glossyLevel * 0.5);
    keyLight.position.set(dx * 5, dy * 5 + 1.0, dz * 5);
    fillLight.color.set(palette.fillColorHex);
    fillLight.intensity = palette.ambientIntensity * 0.65;
    fillLight.position.set(-dx * 4, Math.max(0.8, 2.2 - dy), -dz * 3 + 2.5);
    lightHandle.position.set(
      panTarget.x + dx * 2.1,
      panTarget.y + dy * 2.1,
      panTarget.z + dz * 2.1,
    );
    lightHandle.visible = config.keyLightIntensity > 0;

    uEmissionStrength.value = config.emissionBloom ? 1.0 : 0.0;
    uGlossy.value = glossyLevel;

    rimLight.color.set(palette.rimColorHex);
    rimLight.intensity = profile.defaultRimStrength * (0.7 + glossyLevel * 0.55);
    rimLight.position.set(-dx * 4, Math.max(1.2, dy * 3), -dz * 4);

    const isFullWire = config.wireframeMode === 'wireframe';
    for (const mat of managedMaterials) {
      if (mat.userData?.isWireOverlay) continue;
      if ('wireframe' in mat) {
        (mat as { wireframe: boolean }).wireframe = isFullWire;
      }
    }

    syncDrawVisibility();
    scheduleRender();
  };

  const loadOptionalTexture = (
    url: string | null | undefined,
    isSrgb: boolean,
    flipY: boolean,
    gen: number,
  ): Promise<InstanceType<typeof THREE.Texture> | null> => {
    if (!url) return Promise.resolve(null);
    return new Promise((resolve) => {
      textureLoader.setCrossOrigin('anonymous');
      textureLoader.load(
        url,
        (tex) => {
          if (disposed || gen !== buildGeneration) {
            tex.dispose();
            resolve(null);
            return;
          }
          tex.colorSpace = isSrgb ? THREE.SRGBColorSpace : THREE.NoColorSpace;
          tex.flipY = flipY;
          tex.wrapS = THREE.RepeatWrapping;
          tex.wrapT = THREE.RepeatWrapping;
          tex.generateMipmaps = true;
          tex.minFilter = THREE.LinearMipmapLinearFilter;
          tex.magFilter = THREE.LinearFilter;
          tex.anisotropy = textureAnisotropy;
          tex.needsUpdate = true;
          loadedTextures.push(tex);
          resolve(tex);
        },
        undefined,
        () => {
          console.warn('3D texture failed to load:', url);
          resolve(null);
        },
      );
    });
  };

  const syncSkullProxyAndPortrait = () => {
    const allowed = isHumanoidLikeEntity(currentPayload.entityKind);
    if (!allowed || currentPayload.meshes.length === 0) {
      skullProxyMesh.visible = false;
      cachedPortraitFraming = null;
      return;
    }
    const upAxis = currentPayload.upAxis === 'z' ? 'z' : 'y';
    const bodyBounds = computeCanonicalAabb(currentPayload.meshes, upAxis);
    if (!bodyBounds || bodyBounds.height < 0.25) {
      skullProxyMesh.visible = false;
      cachedPortraitFraming = null;
      return;
    }
    const anchor = currentPayload.headAnchor ?? null;
    const hf =
      motionController?.getHeadFrame() ??
      (anchor
        ? estimateHeadFrameFromAnchor(anchor)
        : estimateHeadFrame({
            anatHeight: bodyBounds.height,
            neckY: bodyBounds.minY + bodyBounds.height * 0.83,
            centerX: (bodyBounds.minX + bodyBounds.maxX) * 0.5,
            centerZ: (bodyBounds.minZ + bodyBounds.maxZ) * 0.5,
            crownY: bodyBounds.maxY,
          }));
    skullProxyMesh.position.set(hf.skullCenter[0], hf.skullCenter[1], hf.skullCenter[2]);
    skullProxyMesh.scale.set(hf.skullRadii[0], hf.skullRadii[1], hf.skullRadii[2]);

    const hasFace =
      currentPayload.faceSource === 'mod' ||
      currentPayload.faceSource === 'fbx' ||
      currentPayload.faceSource === 'base_asset' ||
      drawNodes.some((n) => n.isFace);
    const autoShow =
      !hasFace &&
      (currentPayload.entityKind === 'hair_only' ||
        currentPayload.entityKind === 'humanoid_headless');
    skullProxyMesh.visible = autoShow;

    const crop = computePortraitCropBounds(bodyBounds, hf, 0.08);
    const cropMidX = (crop.minX + crop.maxX) * 0.5;
    const cropMidY = (crop.minY + crop.maxY) * 0.5;
    const cropMidZ = (crop.minZ + crop.maxZ) * 0.5;
    const worldCenter = new THREE.Vector3(cropMidX, cropMidY, cropMidZ).applyMatrix4(
      rootGroup.matrixWorld,
    );
    const scaledCropH = crop.height * rootGroup.scale.y;
    const halfFovTan = Math.tan(((camera.fov * Math.PI) / 180) * 0.5);
    const portraitDist = Math.max(
      0.45,
      Math.min(3.5, (scaledCropH * 0.58) / Math.max(halfFovTan, 0.1)),
    );
    cachedPortraitFraming = {
      targetX: worldCenter.x,
      targetY: worldCenter.y,
      targetZ: worldCenter.z,
      distance: portraitDist,
    };
  };

  const buildModel = (payload: Mod3dScenePayload, config: Mod3dLightingConfig) => {
    const myGen = ++buildGeneration;
    clearModel();
    currentPayload = payload;
    const profile = resolveShaderProfile(payload.profileId);
    const hasRealMeshes = payload.meshes.length > 0;
    const gradientMap = buildToonGradientMap(0.08, 0.5);
    activeGradientMap = gradientMap;
    const isZUp = hasRealMeshes && payload.upAxis === 'z';
    const shouldReconstructNormalZ = payload.reconstructNormalZ !== false;

    const createSurfaceMaterialForConfig = (
      matConfig: Mod3dLightingConfig,
      diffuseMap: InstanceType<typeof THREE.Texture> | null,
      lightMap: InstanceType<typeof THREE.Texture> | null,
      normalMap: InstanceType<typeof THREE.Texture> | null,
      emissionMap: InstanceType<typeof THREE.Texture> | null,
      isFace?: boolean,
    ) =>
      buildSurfaceMaterial({
        THREE,
        WEBGPU,
        TSL,
        uniforms: tslUniforms,
        profile,
        reconstructNormalZ: shouldReconstructNormalZ,
        isFace,
        gradientMap,
        matConfig,
        diffuseMap,
        lightMap,
        normalMap,
        emissionMap,
        onRegisterMaterial: (mat) => managedMaterials.push(mat),
      });
    activeSurfaceFactory = createSurfaceMaterialForConfig;

    // Anti-Z-fighting wireframe overlay material (skipped on lightweight card hover tier).
    const wireOverlayMat = new THREE.MeshBasicMaterial({
      color: 0x181c24,
      wireframe: true,
      transparent: true,
      opacity: 0.45,
      polygonOffset: true,
      polygonOffsetFactor: -1,
      polygonOffsetUnits: -1,
    });
    wireOverlayMat.userData = { isWireOverlay: true };
    activeWireOverlayMat = wireOverlayMat;
    managedMaterials.push(wireOverlayMat);

    // No chunky 3D BoxGeometry slab fallback: leave scene clear so UI shows crisp 2D preview/loading state.
    if (!hasRealMeshes) {
      applyLightingToScene(config);
      currentBuildReady = Promise.resolve();
      return;
    }

    // Progressive reveal step 1: attach geometry immediately with neutral clay material so the real silhouette shows on frame 1.
    const clayMat = new THREE.MeshStandardMaterial({
      color: 0xcad3df,
      roughness: 0.72,
      metalness: 0.05,
      wireframe: config.wireframeMode === 'wireframe',
    });
    cachedSurfaceMaterials.push(clayMat);
    managedMaterials.push(clayMat);

    payload.meshes.forEach((item, index) => {
      const geo = new THREE.BufferGeometry();
      // Clone position/normal buffers so live motion deformation (idle/jiggle) never mutates
      // shared payload or sceneContextCache Float32Arrays in place.
      geo.setAttribute('position', new THREE.BufferAttribute(new Float32Array(item.positions), 3));
      // ReNormal toggle (AnimeStudio Ctrl+N): authored normals vs recomputed vertex normals.
      if (item.normals && !config.recomputeNormals) {
        geo.setAttribute('normal', new THREE.BufferAttribute(new Float32Array(item.normals), 3));
      } else {
        geo.computeVertexNormals();
      }
      if (item.uvs) {
        geo.setAttribute('uv', new THREE.BufferAttribute(item.uvs, 2));
      }
      if (item.colors) {
        geo.setAttribute('color', new THREE.BufferAttribute(item.colors, 3));
      }
      if (item.outlineWeights) {
        geo.setAttribute('outlineWeight', new THREE.BufferAttribute(item.outlineWeights, 1));
      }
      geo.setIndex(new THREE.BufferAttribute(item.indices, 1));
      geo.computeBoundingBox();
      managedGeometries.push(geo);

      const mesh = new THREE.Mesh(geo, clayMat);
      mesh.userData.drawIndex = index;
      modelGroup.add(mesh);

      const wireMesh = new THREE.Mesh(geo, wireOverlayMat);
      wireMesh.visible = !isCardTier && config.wireframeMode === 'overlay';
      if (!isCardTier) {
        wireOverlayGroup.add(wireMesh);
      }

      const key = texSetKey(resolveMeshTexSet(payload, item));
      const labelOrId = item.label ?? item.id ?? '';
      const isFace = /face|brow|eye/i.test(labelOrId);
      const isFaceDetailOverlay = /brow|eyestar|lash|face_eye/i.test(labelOrId);
      let outlineMesh: InstanceType<typeof THREE.Mesh> | undefined;
      if (!isCardTier && !isFaceDetailOverlay && geo.getAttribute('normal')) {
        try {
          const outlineMat = createAnimeOutlineMaterial({
            THREE,
            WEBGPU,
            TSL,
            uOutlineWidth,
            isFace,
            hasOutlineWeights: Boolean(item.outlineWeights),
          });
          managedMaterials.push(outlineMat);
          outlineMesh = new THREE.Mesh(geo, outlineMat);
          outlineMesh.visible = config.toonShadows && config.wireframeMode !== 'wireframe';
          outlineGroup.add(outlineMesh);
        } catch (err) {
          console.warn('Anime outline material skipped:', err);
        }
      }
      drawNodes.push({
        id: item.id ?? `draw-${index}`,
        texKey: key,
        isFace,
        surface: mesh,
        wireOverlay: wireMesh,
        outline: outlineMesh,
        sourcePositions: item.positions,
        sourceNormals: item.normals,
      });
      if (!isCardTier) {
        motionMeshEntries.push({
          id: item.id ?? `draw-${index}`,
          geo,
          isFace,
          upAxis: isZUp ? 'z' : 'y',
        });
      }
    });

    if (motionController) {
      motionController.setHairPhysicsAllowed(isHumanoidLikeEntity(payload.entityKind));
      motionController.setHeadAnchor(payload.headAnchor ?? null);
      motionController.attachMeshes(motionMeshEntries);
    }

    if (isZUp) {
      modelGroup.rotation.x = -Math.PI / 2;
      wireOverlayGroup.rotation.x = -Math.PI / 2;
      outlineGroup.rotation.x = -Math.PI / 2;
    }

    syncDrawVisibility();
    fitToVisibleBounds();
    rootGroup.updateMatrixWorld(true);
    syncSkullProxyAndPortrait();
    applyLightingToScene(config);

    // Progressive reveal step 2: load unique texture sets in parallel (capped at 6) and swap materials without rebuilding geometry.
    // Both decoded DDS PNGs and card thumbnails store row 0 at the image top;
    // bufferDecoder converts DirectX V -> OpenGL V (1 - v), matching Three.js flipY = true.
    const textureFlipY = true;
    const shouldLoadAuxMaps = !isCardTier;
    const uniqueSets = new Map<string, Mod3dTextureSetUrls>();
    for (const mesh of payload.meshes) {
      const set = resolveMeshTexSet(payload, mesh);
      const key = texSetKey(set);
      if (!uniqueSets.has(key)) uniqueSets.set(key, set);
    }

    const urlCache = new Map<string, Promise<InstanceType<typeof THREE.Texture> | null>>();
    const loadCached = (url: string | null | undefined, isSrgb: boolean, flipY: boolean) => {
      if (!url) return Promise.resolve(null);
      const cacheKey = `${url}|${isSrgb ? 1 : 0}|${flipY ? 1 : 0}`;
      const existing = urlCache.get(cacheKey);
      if (existing) return existing;
      const promise = loadOptionalTexture(url, isSrgb, flipY, myGen);
      urlCache.set(cacheKey, promise);
      return promise;
    };

    const loadAll = async () => {
      const entries = Array.from(uniqueSets.entries());
      await runWithConcurrency(entries, 6, async ([key, set]) => {
        const [diffuseMap, lightMap, normalMap, emissionMap] = await Promise.all([
          loadCached(set.diffuseUrl, true, textureFlipY),
          shouldLoadAuxMaps ? loadCached(set.lightMapUrl, false, textureFlipY) : null,
          shouldLoadAuxMaps ? loadCached(set.normalMapUrl, false, textureFlipY) : null,
          shouldLoadAuxMaps ? loadCached(set.emissionMapUrl, true, textureFlipY) : null,
        ]);
        if (disposed || myGen !== buildGeneration) return;
        loadedTexSets.set(key, { diffuseMap, lightMap, normalMap, emissionMap });
      });
      if (disposed || myGen !== buildGeneration) return;
      // Swap clay materials with final per-draw materials without touching geometry.
      rebuildMaterialsOnly(currentConfig);
    };
    currentBuildReady = loadAll();
  };

  const rebuildMaterialsOnly = (nextConfig: Mod3dLightingConfig) => {
    if (!activeSurfaceFactory || drawNodes.length === 0) {
      applyLightingToScene(nextConfig);
      return;
    }
    const oldSurface = new Set(cachedSurfaceMaterials);
    for (const mat of oldSurface) {
      mat.dispose();
    }
    const keepMats = managedMaterials.filter((m) => !oldSurface.has(m));
    managedMaterials.length = 0;
    managedMaterials.push(...keepMats);
    if (activeWireOverlayMat && !managedMaterials.includes(activeWireOverlayMat)) {
      managedMaterials.push(activeWireOverlayMat);
    }
    cachedSurfaceMaterials = [];

    const rebuiltByKey = new Map<
      string,
      { dispose: () => void; userData?: Record<string, unknown> }
    >();
    for (const node of drawNodes) {
      const matCacheKey = `${node.texKey}|${node.isFace ? 1 : 0}`;
      let mat = rebuiltByKey.get(matCacheKey);
      if (!mat) {
        const record = loadedTexSets.get(node.texKey);
        mat = activeSurfaceFactory(
          nextConfig,
          (record?.diffuseMap as InstanceType<typeof THREE.Texture> | null) ?? null,
          (record?.lightMap as InstanceType<typeof THREE.Texture> | null) ?? null,
          (record?.normalMap as InstanceType<typeof THREE.Texture> | null) ?? null,
          (record?.emissionMap as InstanceType<typeof THREE.Texture> | null) ?? null,
          node.isFace,
        );
        rebuiltByKey.set(matCacheKey, mat);
        cachedSurfaceMaterials.push(mat);
      }
      node.surface.material = mat;
    }
    applyLightingToScene(nextConfig);
  };

  const unbindPointerControls = bindOrbitPointerControls({
    domElement: renderer.domElement,
    onDragModeChange: (mode) => {
      dragMode = mode;
    },
    onOrbit: (dx, dy) => {
      targetYaw -= dx * 0.01;
      targetPitch = Math.max(-1.1, Math.min(1.1, targetPitch + dy * 0.01));
      motionController?.feedOrbitDelta(dx, 0.016);
      scheduleRender();
    },
    onPan: (dx, dy) => {
      const panScale = targetDistance * 0.0018;
      const right = new THREE.Vector3().setFromMatrixColumn(camera.matrix, 0);
      const up = new THREE.Vector3().setFromMatrixColumn(camera.matrix, 1);
      desiredPanTarget.addScaledVector(right, -dx * panScale);
      desiredPanTarget.addScaledVector(up, dy * panScale);
      scheduleRender();
    },
    onZoom: (deltaY) => {
      targetDistance = Math.min(6, Math.max(1.0, targetDistance + deltaY * 0.002));
      scheduleRender();
    },
    onReset: () => {
      targetYaw = DEFAULT_YAW;
      targetPitch = DEFAULT_PITCH;
      targetDistance = DEFAULT_DISTANCE;
      desiredPanTarget.set(0, DEFAULT_TARGET_Y, 0);
      scheduleRender();
    },
  });

  const onVisibilityChange = () => {
    if (!document.hidden && (autoRotate || motionController?.isActive())) {
      lastFrameMs = 0;
      scheduleRender();
    }
  };
  document.addEventListener('visibilitychange', onVisibilityChange);

  let observedContainer: HTMLElement | null = container;
  const resizeObserver = new ResizeObserver((entries) => {
    const entry = entries[0];
    if (!entry || disposed) return;
    const nextW = Math.max(1, Math.floor(entry.contentRect.width));
    const nextH = Math.max(1, Math.floor(entry.contentRect.height));
    syncRendererSize(nextW, nextH);
    scheduleRender();
  });
  resizeObserver.observe(container);

  buildModel(initialPayload, initialConfig);

  return {
    updateLighting(nextConfig) {
      const geometryRebuildNeeded = nextConfig.recomputeNormals !== currentConfig.recomputeNormals;
      const materialRebuildNeeded =
        nextConfig.toonShadows !== currentConfig.toonShadows ||
        nextConfig.alphaCutout !== currentConfig.alphaCutout ||
        nextConfig.doubleSided !== currentConfig.doubleSided;
      currentConfig = nextConfig;
      if (geometryRebuildNeeded) {
        buildModel(currentPayload, nextConfig);
      } else if (materialRebuildNeeded) {
        rebuildMaterialsOnly(nextConfig);
      } else {
        applyLightingToScene(nextConfig);
      }
    },
    setPayload(nextPayload) {
      const hasMatchingTopology =
        drawNodes.length > 0 &&
        drawNodes.length === nextPayload.meshes.length &&
        currentPayload.upAxis === nextPayload.upAxis &&
        currentPayload.profileId === nextPayload.profileId &&
        nextPayload.meshes.every((item, idx) => {
          const node = drawNodes[idx];
          if (!node) return false;
          const expectedId = item.id ?? `draw-${idx}`;
          if (node.id !== expectedId) return false;
          const geo = node.surface.geometry as
            InstanceType<typeof THREE.BufferGeometry> | undefined;
          const posAttr = geo?.getAttribute('position') as
            InstanceType<typeof THREE.BufferAttribute> | undefined;
          return Boolean(posAttr && posAttr.array.length === item.positions.length);
        });

      if (hasMatchingTopology) {
        const nextTexKeys = nextPayload.meshes.map((item) =>
          texSetKey(resolveMeshTexSet(nextPayload, item)),
        );
        const texturesChanged = nextTexKeys.some((k, idx) => drawNodes[idx]?.texKey !== k);
        currentPayload = nextPayload;

        // Patch geometry attributes ONLY for meshes whose source position/normal buffers actually
        // changed (Body Shape sliders). Texture-only hot-swaps (Hair Preset, Hair Sheen, Ombre,
        // Skin/Tan/Wet) must leave geometry & motionController rest bases completely untouched.
        const updatedMotionPositions: Array<{ index: number; positions: Float32Array }> = [];
        let anyGeometryChanged = false;
        nextPayload.meshes.forEach((item, idx) => {
          const node = drawNodes[idx]!;
          const positionsChanged = node.sourcePositions !== item.positions;
          const normalsChanged = node.sourceNormals !== item.normals;
          if (!positionsChanged && !normalsChanged) {
            return;
          }
          anyGeometryChanged = true;
          const geo = node.surface.geometry as InstanceType<typeof THREE.BufferGeometry>;
          if (positionsChanged) {
            const posAttr = geo.getAttribute('position') as InstanceType<
              typeof THREE.BufferAttribute
            >;
            (posAttr.array as Float32Array).set(item.positions);
            posAttr.needsUpdate = true;
            const bvhGeo = geo as BvhBufferGeometry;
            if (bvhGeo.boundsTree) {
              bvhGeo.boundsTree = undefined;
            }
            node.sourcePositions = item.positions;
            updatedMotionPositions.push({ index: idx, positions: item.positions });
          }
          if (item.normals && !currentConfig.recomputeNormals) {
            const normAttr = geo.getAttribute('normal') as
              InstanceType<typeof THREE.BufferAttribute> | undefined;
            if (normAttr && normAttr.array.length === item.normals.length) {
              (normAttr.array as Float32Array).set(item.normals);
              normAttr.needsUpdate = true;
            } else {
              geo.setAttribute(
                'normal',
                new THREE.BufferAttribute(new Float32Array(item.normals), 3),
              );
            }
          } else {
            geo.computeVertexNormals();
          }
          node.sourceNormals = item.normals;
          if (positionsChanged) {
            geo.computeBoundingBox();
            geo.computeBoundingSphere();
          }
        });

        if (updatedMotionPositions.length > 0 && motionController) {
          motionController.updateBasePositionsBatch(updatedMotionPositions);
        }

        if (!texturesChanged) {
          if (anyGeometryChanged) {
            scheduleRender();
          }
          return;
        }

        // Seamless in-place texture hot-swap (Skin/Tan/Wet/Recolor sliders):
        // Load only newly-referenced texture sets and swap materials without clay flash or camera reset.
        const myGen = ++buildGeneration;
        const textureFlipY = true;
        const shouldLoadAuxMaps = !isCardTier;
        const missingSets = new Map<string, Mod3dTextureSetUrls>();
        nextPayload.meshes.forEach((item, idx) => {
          const key = nextTexKeys[idx]!;
          if (!loadedTexSets.has(key) && !missingSets.has(key)) {
            missingSets.set(key, resolveMeshTexSet(nextPayload, item));
          }
        });

        const swapUrls = new Map<string, Promise<InstanceType<typeof THREE.Texture> | null>>();
        const loadSwapUrl = (url: string | null | undefined, isSrgb: boolean) => {
          if (!url) return Promise.resolve(null);
          const ck = `${url}|${isSrgb ? 1 : 0}`;
          const existing = swapUrls.get(ck);
          if (existing) return existing;
          const p = loadOptionalTexture(url, isSrgb, textureFlipY, myGen);
          swapUrls.set(ck, p);
          return p;
        };

        const applyHotSwap = async () => {
          const entries = Array.from(missingSets.entries());
          if (entries.length > 0) {
            await runWithConcurrency(entries, 6, async ([key, set]) => {
              const [diffuseMap, lightMap, normalMap, emissionMap] = await Promise.all([
                loadSwapUrl(set.diffuseUrl, true),
                shouldLoadAuxMaps ? loadSwapUrl(set.lightMapUrl, false) : null,
                shouldLoadAuxMaps ? loadSwapUrl(set.normalMapUrl, false) : null,
                shouldLoadAuxMaps ? loadSwapUrl(set.emissionMapUrl, true) : null,
              ]);
              if (disposed || myGen !== buildGeneration) return;
              loadedTexSets.set(key, { diffuseMap, lightMap, normalMap, emissionMap });
            });
          }
          if (disposed || myGen !== buildGeneration) return;
          nextTexKeys.forEach((key, idx) => {
            if (drawNodes[idx]) {
              drawNodes[idx]!.texKey = key;
            }
          });
          rebuildMaterialsOnly(currentConfig);

          const activeTexKeys = new Set<string>();
          for (const node of drawNodes) {
            activeTexKeys.add(node.texKey);
          }
          for (const key of Array.from(loadedTexSets.keys())) {
            if (!activeTexKeys.has(key)) {
              loadedTexSets.delete(key);
            }
          }
          const liveTextures = new Set<{ dispose: () => void }>();
          if (activeGradientMap) {
            liveTextures.add(activeGradientMap);
          }
          for (const record of loadedTexSets.values()) {
            for (const tex of [
              record.diffuseMap,
              record.lightMap,
              record.normalMap,
              record.emissionMap,
            ]) {
              if (tex && typeof (tex as { dispose?: unknown }).dispose === 'function') {
                liveTextures.add(tex as { dispose: () => void });
              }
            }
          }
          let writeIdx = 0;
          for (let i = 0; i < loadedTextures.length; i += 1) {
            const tex = loadedTextures[i]!;
            if (liveTextures.has(tex)) {
              loadedTextures[writeIdx] = tex;
              writeIdx += 1;
            } else {
              tex.dispose();
            }
          }
          loadedTextures.length = writeIdx;
        };
        currentBuildReady = applyHotSwap();
        return;
      }

      buildModel(nextPayload, currentConfig);
    },
    setHiddenDrawIds(nextHiddenIds) {
      hiddenDrawIds = nextHiddenIds;
      syncDrawVisibility();
      scheduleRender();
    },
    setCameraPreset(preset) {
      if (preset === 'portrait') {
        syncSkullProxyAndPortrait();
        if (cachedPortraitFraming) {
          targetYaw = 0;
          targetPitch = 0.04;
          targetDistance = cachedPortraitFraming.distance;
          desiredPanTarget.set(
            cachedPortraitFraming.targetX,
            cachedPortraitFraming.targetY,
            cachedPortraitFraming.targetZ,
          );
          scheduleRender();
          return;
        }
      }
      targetYaw = preset === 'back' ? Math.PI : preset === 'side' ? Math.PI / 2 : 0;
      targetPitch = 0.08;
      targetDistance = DEFAULT_DISTANCE;
      desiredPanTarget.set(0, DEFAULT_TARGET_Y, 0);
      scheduleRender();
    },
    setAutoRotate(enabled) {
      autoRotate = enabled;
      lastFrameMs = 0;
      if (enabled) {
        scheduleRender();
      }
    },
    setAnimationMode(mode) {
      if (!motionController) return;
      motionController.setAnimationMode(mode);
      lastFrameMs = 0;
      scheduleRender();
    },
    setJiggleIntensity(intensity) {
      if (!motionController) return;
      motionController.setJiggleIntensity(intensity);
      if (motionController.isActive()) {
        lastFrameMs = 0;
        scheduleRender();
      }
    },
    triggerJiggleImpulse(strength = 1.0) {
      if (!motionController) return;
      motionController.triggerImpulse(strength);
      lastFrameMs = 0;
      scheduleRender();
    },
    async exportGlbBytes() {
      if (disposed || currentPayload.meshes.length === 0) return null;
      await currentBuildReady;
      if (disposed || currentPayload.meshes.length === 0) return null;
      motionController?.resetToNeutralPose();
      const { exportSceneToGlbBytes } = await import('./glbExporter');
      const exclude = new Set(EXPORT_EXCLUDE_NAMES);
      for (const node of drawNodes) {
        if (node.wireOverlay) {
          const obj = node.wireOverlay as { name?: string };
          if (obj.name) exclude.add(obj.name);
        }
      }
      const prevWire = wireOverlayGroup.visible;
      const prevOutline = outlineGroup.visible;
      wireOverlayGroup.visible = false;
      outlineGroup.visible = false;
      try {
        return await exportSceneToGlbBytes(rootGroup, { excludeNames: exclude });
      } finally {
        wireOverlayGroup.visible = prevWire;
        outlineGroup.visible = prevOutline;
        scheduleRender();
      }
    },
    async recordShowcaseWebm(kind, options) {
      if (disposed || currentPayload.meshes.length === 0) {
        throw new Error('No 3D model loaded to record.');
      }
      await currentBuildReady;
      const { recordCanvasShowcaseWebm } = await import('./showcaseRecorder');
      const prevYaw = targetYaw;
      const prevPitch = targetPitch;
      const prevDist = targetDistance;
      const prevPan = desiredPanTarget.clone();
      const prevAutoRotate = autoRotate;
      const prevAnim = motionController?.getAnimationMode() ?? 'pose';
      const prevLightVis = lightHandle.visible;
      const prevFloorVis = floorDisc.visible;

      autoRotate = false;
      lightHandle.visible = false;
      floorDisc.visible = false;
      if (kind === 'head_turn') {
        syncSkullProxyAndPortrait();
        if (cachedPortraitFraming) {
          targetYaw = 0;
          targetPitch = 0.04;
          targetDistance = Math.min(2.4, cachedPortraitFraming.distance * 1.18);
          desiredPanTarget.set(
            cachedPortraitFraming.targetX,
            cachedPortraitFraming.targetY,
            cachedPortraitFraming.targetZ,
          );
        }
        motionController?.setAnimationMode('head_turn');
      } else {
        targetPitch = 0.08;
        targetDistance = DEFAULT_DISTANCE;
        desiredPanTarget.set(0, DEFAULT_TARGET_Y, 0);
      }
      snapCameraToTargets();
      renderOnce();

      try {
        return await recordCanvasShowcaseWebm({
          canvas: renderer.domElement,
          durationMs: 3000,
          fps: 30,
          onProgress: options?.onProgress,
          signal: options?.signal,
          driveFrame: (progress) => {
            if (kind === 'turntable') {
              targetYaw = prevYaw + progress * Math.PI * 2;
              snapCameraToTargets();
            } else {
              motionController?.step(1 / 30, hiddenDrawIds);
            }
            renderOnce();
          },
        });
      } finally {
        targetYaw = prevYaw;
        targetPitch = prevPitch;
        targetDistance = prevDist;
        desiredPanTarget.copy(prevPan);
        snapCameraToTargets();
        autoRotate = prevAutoRotate;
        lightHandle.visible = prevLightVis;
        floorDisc.visible = prevFloorVis;
        motionController?.setAnimationMode(prevAnim);
        renderOnce();
        scheduleRender();
      }
    },
    fitToVisible() {
      fitToVisibleBounds();
      targetPitch = DEFAULT_PITCH;
      targetDistance = DEFAULT_DISTANCE;
      desiredPanTarget.set(0, DEFAULT_TARGET_Y, 0);
      scheduleRender();
    },
    resetView() {
      targetYaw = DEFAULT_YAW;
      targetPitch = DEFAULT_PITCH;
      targetDistance = DEFAULT_DISTANCE;
      desiredPanTarget.set(0, DEFAULT_TARGET_Y, 0);
      scheduleRender();
    },
    attachToContainer(nextContainer) {
      if (disposed) return;
      if (observedContainer && observedContainer !== nextContainer) {
        resizeObserver.unobserve(observedContainer);
      }
      observedContainer = nextContainer;
      nextContainer.innerHTML = '';
      nextContainer.appendChild(renderer.domElement);
      const nextW = Math.max(1, nextContainer.clientWidth || 240);
      const nextH = Math.max(1, nextContainer.clientHeight || 240);
      syncRendererSize(nextW, nextH);
      resizeObserver.observe(nextContainer);
      scheduleRender();
    },
    detachFromContainer() {
      if (rafId !== null) {
        cancelAnimationFrame(rafId);
        rafId = null;
      }
      lastFrameMs = 0;
      if (observedContainer) {
        resizeObserver.unobserve(observedContainer);
        observedContainer = null;
      }
      autoRotate = false;
      buildGeneration += 1;
      clearModel();
      renderer.domElement.remove();
    },
    async waitUntilReady() {
      await currentBuildReady;
    },
    pickMeshAtClientPoint(clientX, clientY) {
      if (disposed || drawNodes.length === 0) return null;
      const rect = renderer.domElement.getBoundingClientRect();
      if (rect.width <= 0 || rect.height <= 0) return null;
      const ndc = new THREE.Vector2(
        ((clientX - rect.left) / rect.width) * 2 - 1,
        -((clientY - rect.top) / rect.height) * 2 + 1,
      );
      const raycaster = new THREE.Raycaster() as BvhRaycaster;
      raycaster.firstHitOnly = true;
      raycaster.setFromCamera(ndc, camera);
      const hits: Array<import('three').Intersection> = [];
      const motionDeforming = Boolean(motionController?.isActive());
      for (const node of drawNodes) {
        if (!node.surface.visible) continue;
        const mesh = node.surface as unknown as InstanceType<typeof THREE.Mesh>;
        if (motionDeforming) {
          mesh.raycast(raycaster, hits);
          continue;
        }
        const bvhGeo = mesh.geometry as BvhBufferGeometry | undefined;
        if (bvhGeo && !bvhGeo.boundsTree && bvhGeo.getAttribute('position')?.count >= 3) {
          try {
            bvhGeo.boundsTree = new BVH.MeshBVH(bvhGeo);
          } catch {
            // Fall back to standard Three.js raycast on degenerate geometry.
          }
        }
        if (bvhGeo?.boundsTree) {
          BVH.acceleratedRaycast.call(mesh, raycaster, hits);
        } else {
          mesh.raycast(raycaster, hits);
        }
      }
      if (hits.length === 0) return null;
      hits.sort((a, b) => a.distance - b.distance);
      const first = hits[0];
      if (!first) return null;
      const idx = first.object.userData.drawIndex as number | undefined;
      if (typeof idx !== 'number') return null;
      const meshInput = currentPayload.meshes[idx];
      if (!meshInput) return null;
      const hitUv = first.uv
        ? {
            u: Math.max(0, Math.min(1, first.uv.x)),
            v: Math.max(0, Math.min(1, 1 - first.uv.y)),
          }
        : null;
      return {
        id: meshInput.id ?? `draw-${idx}`,
        label: meshInput.label ?? meshInput.id ?? `Part ${idx + 1}`,
        lightMapRelPath: meshInput.textures?.lightMapRelPath ?? null,
        diffuseRelPath: meshInput.textures?.diffuseRelPath ?? null,
        vertexBufferRelPath: meshInput.vertexBufferRelPath ?? null,
        uv: hitUv,
      };
    },
    async captureSnapshotBase64() {
      if (disposed || currentPayload.meshes.length === 0) return null;
      await currentBuildReady;
      if (disposed || currentPayload.meshes.length === 0) return null;
      snapCameraToTargets();
      motionController?.resetToNeutralPose();
      const prevLightHandleVisible = lightHandle.visible;
      const prevFloorVisible = floorDisc.visible;
      lightHandle.visible = false;
      floorDisc.visible = false;
      renderOnce();
      lightHandle.visible = prevLightHandleVisible;
      floorDisc.visible = prevFloorVisible;
      if (typeof renderer.domElement.toBlob !== 'function') {
        scheduleRender();
        return null;
      }
      const encoded = await encodeCanvasWebpBase64(renderer.domElement);
      scheduleRender();
      return encoded;
    },
    dispose() {
      if (disposed) return;
      disposed = true;
      buildGeneration += 1;
      if (rafId !== null) {
        cancelAnimationFrame(rafId);
        rafId = null;
      }
      resizeObserver.disconnect();
      document.removeEventListener('visibilitychange', onVisibilityChange);
      unbindPointerControls();
      motionController?.dispose();
      clearModel();
      skullProxyGeo.dispose();
      skullProxyMat.dispose();
      floorGeo.dispose();
      floorMat.dispose();
      lightHandleTex.dispose();
      lightHandle.material.dispose();
      renderer.dispose();
    },
  };
}
