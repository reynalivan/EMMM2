import type * as ThreeTypes from 'three';
import type * as WebGpuTypes from 'three/webgpu';
import type * as TslTypes from 'three/tsl';
import type { Mod3dLightingConfig } from '../model/lightingConfig';
import type { ShaderProfileDescriptor } from '../model/shaderProfiles';

export function createTslLightingUniforms(
  THREE: typeof ThreeTypes,
  TSL: typeof TslTypes,
  initialConfig: Mod3dLightingConfig,
  initLightDir: [number, number, number],
  palette: {
    keyColorHex: string;
    shadowTintHex: string;
    fillColorHex: string;
    ambientIntensity: number;
    rimColorHex: string;
  },
) {
  return {
    uEmissionStrength: TSL.uniform(initialConfig.emissionBloom ? 1.0 : 0.0),
    uGlossy: TSL.uniform(
      initialConfig.glossyIntensity ?? (initialConfig.glossyMaterials ? 1.0 : 0.0),
    ),
    uKeyLightDir: TSL.uniform(new THREE.Vector3(initLightDir[0], initLightDir[1], initLightDir[2])),
    uKeyLightColor: TSL.uniform(new THREE.Color(palette.keyColorHex)),
    uKeyLightIntensity: TSL.uniform(initialConfig.keyLightIntensity),
    uShadowTintColor: TSL.uniform(new THREE.Color(palette.shadowTintHex)),
    uFillLightDir: TSL.uniform(new THREE.Vector3(-0.5, 0.35, 0.75).normalize()),
    uFillLightColor: TSL.uniform(new THREE.Color(palette.fillColorHex)),
    uFillIntensity: TSL.uniform(palette.ambientIntensity),
    uRimLightColor: TSL.uniform(new THREE.Color(palette.rimColorHex)),
    uRimStrength: TSL.uniform(0.22),
    uOutlineWidth: TSL.uniform(0.0026),
  };
}

export function createAnimeOutlineMaterial(params: {
  THREE: typeof ThreeTypes;
  WEBGPU: typeof WebGpuTypes;
  TSL: typeof TslTypes;
  uOutlineWidth: TslLightingUniforms['uOutlineWidth'];
  isFace: boolean;
  hasOutlineWeights?: boolean;
}): ThreeTypes.Material {
  const { THREE, WEBGPU, TSL, uOutlineWidth, isFace, hasOutlineWeights = false } = params;
  const mat = new WEBGPU.MeshBasicNodeMaterial();
  const baseThickness = isFace ? uOutlineWidth.mul(0.32) : uOutlineWidth;
  const thickness = hasOutlineWeights
    ? baseThickness.mul(
        TSL.clamp(TSL.attribute('outlineWeight', 'float'), TSL.float(0.12), TSL.float(1.2)),
      )
    : baseThickness;
  mat.positionNode = TSL.positionLocal.add(TSL.normalLocal.mul(thickness));
  mat.colorNode = TSL.color(0x281b21);
  mat.side = THREE.BackSide;
  return mat;
}

export type TslLightingUniforms = ReturnType<typeof createTslLightingUniforms>;

export function createKeyLightHandleTexture(THREE: typeof ThreeTypes) {
  const lightCanvas = document.createElement('canvas');
  lightCanvas.width = 64;
  lightCanvas.height = 64;
  const lightCtx = lightCanvas.getContext('2d');
  if (lightCtx) {
    const grad = lightCtx.createRadialGradient(32, 32, 2, 32, 32, 28);
    grad.addColorStop(0, 'rgba(255,252,235,0.95)');
    grad.addColorStop(0.4, 'rgba(255,220,130,0.45)');
    grad.addColorStop(1, 'rgba(255,200,90,0)');
    lightCtx.fillStyle = grad;
    lightCtx.fillRect(0, 0, 64, 64);
  }
  return new THREE.CanvasTexture(lightCanvas);
}

export function createToonGradientMap(
  THREE: typeof ThreeTypes,
  softness: number,
  threshold: number,
) {
  const size = 128;
  const data = new Uint8Array(size * 4);
  for (let i = 0; i < size; i += 1) {
    const t = i / (size - 1);
    const edge0 = Math.max(0, threshold - softness * 0.5);
    const edge1 = Math.min(1, threshold + softness * 0.5);
    const ratio =
      edge1 > edge0
        ? Math.min(1, Math.max(0, (t - edge0) / (edge1 - edge0)))
        : t >= threshold
          ? 1
          : 0;
    const smooth = ratio * ratio * (3 - 2 * ratio);
    const shade = Math.round((0.42 + smooth * 0.58) * 255);
    const idx = i * 4;
    data[idx] = shade;
    data[idx + 1] = shade;
    data[idx + 2] = shade;
    data[idx + 3] = 255;
  }
  const tex = new THREE.DataTexture(data, size, 1, THREE.RGBAFormat);
  tex.minFilter = THREE.LinearFilter;
  tex.magFilter = THREE.LinearFilter;
  tex.needsUpdate = true;
  return tex;
}

function buildTslNormalMapNode(
  TSL: typeof TslTypes,
  normalTex: ThreeTypes.Texture,
  reconstructNormalZ: boolean,
) {
  const ns = TSL.texture(normalTex);
  if (!reconstructNormalZ) {
    return TSL.normalMap(ns);
  }
  const nx = ns.r.mul(2).sub(1);
  const ny = ns.g.mul(2).sub(1);
  const nz = TSL.sqrt(TSL.max(TSL.float(0), TSL.float(1).sub(nx.mul(nx)).sub(ny.mul(ny))));
  const packedNormal = TSL.vec4(ns.r, ns.g, nz.mul(0.5).add(0.5), 1);
  const hasSignal = TSL.step(TSL.float(0.001), nx.mul(nx).add(ny.mul(ny)));
  return TSL.mix(TSL.normalView, TSL.normalMap(packedNormal), hasSignal);
}

export function buildSurfaceMaterial(params: {
  THREE: typeof ThreeTypes;
  WEBGPU: typeof WebGpuTypes;
  TSL: typeof TslTypes;
  uniforms: TslLightingUniforms;
  profile: ShaderProfileDescriptor;
  reconstructNormalZ: boolean;
  isFace?: boolean;
  gradientMap: ThreeTypes.DataTexture;
  matConfig: Mod3dLightingConfig;
  diffuseMap: ThreeTypes.Texture | null;
  lightMap: ThreeTypes.Texture | null;
  normalMap: ThreeTypes.Texture | null;
  emissionMap: ThreeTypes.Texture | null;
  onRegisterMaterial: (mat: ThreeTypes.Material) => void;
}): ThreeTypes.Material {
  const {
    THREE,
    WEBGPU,
    TSL,
    uniforms,
    profile,
    reconstructNormalZ,
    isFace = false,
    gradientMap,
    matConfig,
    diffuseMap,
    lightMap,
    normalMap,
    emissionMap,
    onRegisterMaterial,
  } = params;
  const isFullWire = matConfig.wireframeMode === 'wireframe';
  const useDiffuse = diffuseMap;
  const useNormal = normalMap;
  const useLightMap = lightMap;
  const useEmissionMap = emissionMap;
  const alphaTestValue = matConfig.alphaCutout && !isFace ? 0.45 : 0;
  const surfaceSide =
    matConfig.doubleSided || matConfig.alphaCutout ? THREE.DoubleSide : THREE.FrontSide;

  // Use an unlit custom TSL anime cel shader in toon mode so PBR Lambertian lighting
  // never double-darkens the diffuse texture.
  if (matConfig.toonShadows) {
    try {
      const nodeMat = new WEBGPU.MeshBasicNodeMaterial();
      const baseColor = useDiffuse ? TSL.texture(useDiffuse).rgb : TSL.vec3(0.96, 0.86, 0.8);
      const keyRgb = TSL.vec3(
        uniforms.uKeyLightColor.r,
        uniforms.uKeyLightColor.g,
        uniforms.uKeyLightColor.b,
      );
      const shadowTintRgb = TSL.vec3(
        uniforms.uShadowTintColor.r,
        uniforms.uShadowTintColor.g,
        uniforms.uShadowTintColor.b,
      );
      const fillRgb = TSL.vec3(
        uniforms.uFillLightColor.r,
        uniforms.uFillLightColor.g,
        uniforms.uFillLightColor.b,
      );
      const rimRgb = TSL.vec3(
        uniforms.uRimLightColor.r,
        uniforms.uRimLightColor.g,
        uniforms.uRimLightColor.b,
      );
      const useNormalInToon = Boolean(useNormal && profile.normalChannelRole !== 'none');
      const shadeNormal =
        useNormalInToon && useNormal
          ? TSL.normalize(buildTslNormalMapNode(TSL, useNormal, reconstructNormalZ))
          : TSL.normalWorld;
      const keyDir = useNormalInToon
        ? TSL.normalize(TSL.transformDirection(uniforms.uKeyLightDir, TSL.cameraViewMatrix))
        : TSL.normalize(uniforms.uKeyLightDir);
      const fillDir = useNormalInToon
        ? TSL.normalize(TSL.transformDirection(uniforms.uFillLightDir, TSL.cameraViewMatrix))
        : TSL.normalize(uniforms.uFillLightDir);
      const viewDir = useNormalInToon
        ? TSL.positionViewDirection
        : TSL.normalize(TSL.cameraPosition.sub(TSL.positionWorld));

      const rawNdotl = shadeNormal.dot(keyDir).mul(0.5).add(0.5);
      // Soft spherical-biased ramp on faces prevents harsh polygon nose/cheek shadows.
      const ndotl = isFace ? rawNdotl.mul(0.55).add(0.42) : rawNdotl;

      const hasLm = Boolean(useLightMap && profile.supportsLightMapRgba);
      const lmSample = hasLm && useLightMap ? TSL.texture(useLightMap) : null;
      const isZzmiPacked = profile.id === 'zzmi_packed';
      // HoYo LightMap unpacking (GIMI/SRMI): R = metal/spec hardness, G = toon shadow/AO, B = specular mask.
      // ZZMI MaterialMap unpacking: R = transparency mask (never spec!), G = metallic, B = gloss/specular mask.
      const shadowSignal =
        lmSample && !isZzmiPacked ? ndotl.mul(0.58).add(lmSample.g.mul(0.42)) : ndotl;
      const aoFactor =
        lmSample && !isZzmiPacked
          ? TSL.float(1).sub(TSL.float(0.35).mul(TSL.float(1).sub(lmSample.g)).mul(0.32))
          : TSL.float(1);
      const specSignal = lmSample
        ? isZzmiPacked
          ? lmSample.b.mul(TSL.smoothstep(TSL.float(0.05), TSL.float(0.25), lmSample.b))
          : TSL.max(lmSample.b, lmSample.r.mul(0.85)).mul(
              TSL.smoothstep(TSL.float(0.05), TSL.float(0.25), lmSample.r.add(lmSample.b)),
            )
        : TSL.float(0.2);
      const metalRaw = lmSample ? (isZzmiPacked ? lmSample.g : lmSample.r) : TSL.float(0);
      const metalMask = lmSample
        ? TSL.smoothstep(TSL.float(0.65), TSL.float(0.95), metalRaw)
            .mul(0.55)
            .add(metalRaw.mul(0.45))
        : TSL.float(0);

      // Authentic Genshin/HoYoverse 2-band anime cel ramp: crisp terminator,
      // hue-shifted warm/cool shadow band, and clean face shading without harsh nose shadows.
      const celCore = isFace
        ? TSL.smoothstep(TSL.float(0.3), TSL.float(0.46), shadowSignal)
        : TSL.smoothstep(TSL.float(0.46), TSL.float(0.495), shadowSignal);
      const celUpper = TSL.smoothstep(TSL.float(0.68), TSL.float(0.73), shadowSignal);
      const litColor = baseColor
        .mul(keyRgb)
        .mul(TSL.float(0.98).add(uniforms.uKeyLightIntensity.mul(0.18)));
      const midBandColor = litColor.mul(TSL.float(0.93));
      const fillLift = TSL.max(TSL.float(0), shadeNormal.dot(fillDir))
        .mul(0.1)
        .mul(uniforms.uFillIntensity);
      const shadowBaseFloor = isFace ? 0.84 : 0.66;
      const animeShadowTint = TSL.mix(
        TSL.vec3(1, 1, 1),
        shadowTintRgb,
        TSL.float(isFace ? 0.45 : 0.85),
      );
      const shadowColor = baseColor
        .mul(animeShadowTint)
        .mul(TSL.float(shadowBaseFloor).add(uniforms.uFillIntensity.mul(0.18)))
        .mul(aoFactor)
        .add(baseColor.mul(fillRgb).mul(fillLift));
      const celBase = TSL.mix(shadowColor, midBandColor, celCore);
      const celSurface = TSL.mix(celBase, litColor, celUpper.mul(isFace ? 0.14 : 0.28));

      // Crisp stepped anime hair/gloss specular chip + tight sheen band (respects wet/character NormalMap).
      const halfVec = TSL.normalize(keyDir.add(viewDir));
      const specDot = TSL.max(TSL.float(0), shadeNormal.dot(halfVec));
      const specChip = TSL.smoothstep(TSL.float(0.89), TSL.float(0.92), specDot);
      const specSheen = TSL.smoothstep(TSL.float(0.68), TSL.float(0.72), specDot).mul(0.08);
      const specWeight = isFace ? 0.05 : 0.34;
      const specHighlight = specChip
        .add(specSheen)
        .mul(specSignal)
        .mul(uniforms.uGlossy)
        .mul(specWeight);
      // Warm up specular sheen slightly on dark/tanned skin tones (`R > B`, lower luma)
      // so tanned/bronze skin gleams golden-bronze instead of chalky grey plastic.
      const baseLuma = baseColor.r
        .mul(0.299)
        .add(baseColor.g.mul(0.587))
        .add(baseColor.b.mul(0.114));
      const warmSkinSignal = TSL.clamp(
        baseColor.r.sub(baseColor.b).mul(2.5),
        TSL.float(0),
        TSL.float(1),
      );
      const darkSkinWarmth = TSL.smoothstep(TSL.float(0.62), TSL.float(0.26), baseLuma).mul(
        warmSkinSignal,
      );
      const specTint = TSL.mix(
        keyRgb,
        keyRgb.mul(TSL.vec3(1.06, 0.9, 0.72)),
        darkSkinWarmth.mul(0.65),
      );
      const metalLift = metalMask
        .mul(uniforms.uGlossy)
        .mul(isFace ? 0.0 : 0.12)
        .mul(celCore);

      // Stepped anime Fresnel rim separates silhouette cleanly against dark backgrounds.
      const fresnelNormal = useNormalInToon ? shadeNormal : TSL.normalView;
      const fresnel = TSL.smoothstep(
        TSL.float(0.66),
        TSL.float(0.72),
        TSL.float(1).sub(TSL.abs(fresnelNormal.dot(TSL.positionViewDirection))),
      );
      const rimGate = celCore.mul(0.75).add(0.25);
      const rimTerm = rimRgb
        .mul(fresnel)
        .mul(rimGate)
        .mul(uniforms.uRimStrength)
        .mul(isFace ? 0.1 : 0.28);

      let finalColor = celSurface
        .add(specTint.mul(specHighlight))
        .add(baseColor.mul(metalLift))
        .add(rimTerm);
      if (useEmissionMap) {
        finalColor = finalColor.add(
          TSL.texture(useEmissionMap).rgb.mul(uniforms.uEmissionStrength),
        );
      }

      nodeMat.colorNode = finalColor;
      if (alphaTestValue > 0 && useDiffuse) {
        nodeMat.opacityNode = TSL.texture(useDiffuse).a;
        nodeMat.alphaTest = alphaTestValue;
      }
      nodeMat.side = surfaceSide;
      nodeMat.wireframe = isFullWire;
      onRegisterMaterial(nodeMat);
      return nodeMat;
    } catch (error) {
      console.warn('TSL anime toon material fallback to standard toon material:', error);
    }
  }

  // Non-toon PBR fallback / user toggle mode with bright 3-point scene lights.
  if (
    (useLightMap && profile.supportsLightMapRgba) ||
    (useNormal && profile.normalChannelRole !== 'none') ||
    useEmissionMap
  ) {
    try {
      const nodeMat = new WEBGPU.MeshStandardNodeMaterial();
      nodeMat.colorNode = useDiffuse ? TSL.texture(useDiffuse).rgb : TSL.color(0xf6dccb);
      if (useLightMap && profile.supportsLightMapRgba) {
        const lm = TSL.texture(useLightMap);
        nodeMat.roughnessNode = TSL.mix(
          TSL.float(0.88),
          TSL.float(0.28),
          lm.b.mul(uniforms.uGlossy),
        );
        nodeMat.metalnessNode = lm.r.mul(uniforms.uGlossy).mul(0.25);
      } else {
        nodeMat.roughnessNode = TSL.mix(TSL.float(0.8), TSL.float(0.35), uniforms.uGlossy);
      }
      if (useNormal) {
        nodeMat.normalNode = buildTslNormalMapNode(TSL, useNormal, reconstructNormalZ);
      }
      if (useEmissionMap) {
        nodeMat.emissiveNode = TSL.texture(useEmissionMap).rgb.mul(uniforms.uEmissionStrength);
      }
      if (alphaTestValue > 0 && useDiffuse) {
        nodeMat.opacityNode = TSL.texture(useDiffuse).a;
        nodeMat.alphaTest = alphaTestValue;
      }
      nodeMat.side = surfaceSide;
      nodeMat.wireframe = isFullWire;
      onRegisterMaterial(nodeMat);
      return nodeMat;
    } catch (error) {
      console.warn('TSL standard node material fallback:', error);
    }
  }

  const mat =
    matConfig.toonShadows && profile.supportsToonRamp
      ? new THREE.MeshToonMaterial({
          color: useDiffuse ? 0xffffff : 0xd8dee9,
          map: useDiffuse,
          normalMap: useNormal,
          gradientMap,
          alphaTest: alphaTestValue,
          side: surfaceSide,
          wireframe: isFullWire,
        })
      : new THREE.MeshStandardMaterial({
          color: useDiffuse ? 0xffffff : 0xd8dee9,
          map: useDiffuse,
          normalMap: useNormal,
          roughness: matConfig.glossyMaterials ? 0.35 : 0.8,
          metalness: matConfig.glossyMaterials ? 0.18 : 0.02,
          alphaTest: alphaTestValue,
          side: surfaceSide,
          wireframe: isFullWire,
        });
  onRegisterMaterial(mat);
  return mat;
}
