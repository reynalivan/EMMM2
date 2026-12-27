import type * as ThreeTypes from 'three';
import { MeshBVH } from 'three-mesh-bvh';
import { CANONICAL_FACE_WIDTH_W } from './headFrame';
import { toCanonical, type Bounds3 } from './meshMath';

export interface HairCavityProbe {
  crownY: number | null;
  bangsFrontZ: number | null;
  backSkullZ: number | null;
  cavityWidthX: number | null;
  rayHits: number;
}

export interface BvhFaceRefinement {
  extraScale: number;
  deltaX: number;
  deltaY: number;
  deltaZ: number;
  probe: HairCavityProbe;
}

export interface HeadMeshLike {
  id?: string;
  positions: Float32Array;
  indices?: Uint16Array | Uint32Array | null;
}

const MAX_BVH_TRIS = 24_000;

function computeWidthScale(faceWidthW?: number | null): number {
  const safeW =
    typeof faceWidthW === 'number' && Number.isFinite(faceWidthW) && faceWidthW > 0
      ? faceWidthW
      : CANONICAL_FACE_WIDTH_W;
  return Math.max(0.65, Math.min(1.45, safeW / CANONICAL_FACE_WIDTH_W));
}

function isExternalFaceMesh(id?: string): boolean {
  if (!id) return false;
  return (
    id.startsWith('baseasset-zzmi-template-') ||
    id.startsWith('baseasset-efmi-template-') ||
    id.startsWith('fbx-face-fill-')
  );
}

function percentile(sorted: readonly number[], p: number): number {
  const idx = Math.min(sorted.length - 1, Math.max(0, Math.floor(sorted.length * p)));
  return sorted[idx]!;
}

/**
 * Builds a temporary canonical Y-up `MeshBVH` strictly over the mod's head/hair triangles
 * (`y >= regionMinY`, `|x - centerX| <= 0.19`, `z >= centerZ - 0.24`), capped at 24k tris
 * so construction stays under ~4ms even on 80-draw mega-toggle mods.
 */
function buildHeadHairBvh(
  meshes: readonly HeadMeshLike[],
  upAxis: 'y' | 'z',
  regionMinY: number,
  centerX: number,
  centerZ: number,
  THREE: typeof ThreeTypes,
  wScale = 1,
): { bvh: MeshBVH; geometry: ThreeTypes.BufferGeometry; triCount: number } | null {
  const triBuf: number[] = [];

  for (const mesh of meshes) {
    if (isExternalFaceMesh(mesh.id)) continue;
    const pos = mesh.positions;
    const vCount = Math.floor(pos.length / 3);
    if (vCount < 3) continue;

    const idx = mesh.indices;
    const totalTris = idx ? Math.floor(idx.length / 3) : Math.floor(vCount / 3);
    if (totalTris === 0) continue;

    const stride = Math.max(1, Math.ceil(totalTris / MAX_BVH_TRIS));
    for (let t = 0; t < totalTris && triBuf.length < MAX_BVH_TRIS * 9; t += stride) {
      const i0 = idx ? idx[t * 3]! : t * 3;
      const i1 = idx ? idx[t * 3 + 1]! : t * 3 + 1;
      const i2 = idx ? idx[t * 3 + 2]! : t * 3 + 2;
      if (i0 >= vCount || i1 >= vCount || i2 >= vCount || i0 === i1 || i1 === i2 || i0 === i2) {
        continue;
      }

      const [x0, y0, z0] = toCanonical(pos[i0 * 3]!, pos[i0 * 3 + 1]!, pos[i0 * 3 + 2]!, upAxis);
      const [x1, y1, z1] = toCanonical(pos[i1 * 3]!, pos[i1 * 3 + 1]!, pos[i1 * 3 + 2]!, upAxis);
      const [x2, y2, z2] = toCanonical(pos[i2 * 3]!, pos[i2 * 3 + 1]!, pos[i2 * 3 + 2]!, upAxis);
      if (
        !Number.isFinite(x0) ||
        !Number.isFinite(y0) ||
        !Number.isFinite(z0) ||
        !Number.isFinite(x1) ||
        !Number.isFinite(y1) ||
        !Number.isFinite(z1) ||
        !Number.isFinite(x2) ||
        !Number.isFinite(y2) ||
        !Number.isFinite(z2)
      ) {
        continue;
      }

      const maxY = Math.max(y0, y1, y2);
      if (maxY < regionMinY) continue;
      const cx = (x0 + x1 + x2) / 3;
      const cz = (z0 + z1 + z2) / 3;
      if (Math.abs(cx - centerX) > 0.19 * wScale || cz < centerZ - 0.24 * wScale) continue;

      triBuf.push(x0, y0, z0, x1, y1, z1, x2, y2, z2);
    }
  }

  const triCount = Math.floor(triBuf.length / 9);
  if (triCount < 8) return null;

  const geometry = new THREE.BufferGeometry();
  geometry.setAttribute('position', new THREE.BufferAttribute(new Float32Array(triBuf), 3));
  const bvh = new MeshBVH(geometry);
  return { bvh, geometry, triCount };
}

/**
 * Probes the inner hair cavity around `(centerX, neckY, centerZ)` using `three-mesh-bvh`:
 * - 5 downward crown rays (immune to tall side bunny ears / bows)
 * - 9 front-to-back forehead/eye rays separating front bangs from back-skull hair
 * - 4 lateral temple rays measuring inner hair dome width
 */
export function probeHairCavityWithBvh(
  meshes: readonly HeadMeshLike[],
  upAxis: 'y' | 'z',
  neckY: number,
  centerX: number,
  centerZ: number,
  bodyMaxY: number,
  THREE: typeof ThreeTypes,
  faceWidthW?: number,
): HairCavityProbe | null {
  const s = computeWidthScale(faceWidthW);
  const built = buildHeadHairBvh(meshes, upAxis, neckY - 0.04 * s, centerX, centerZ, THREE, s);
  if (!built) return null;

  const { bvh, geometry } = built;
  const ray = new THREE.Ray();
  let rayHits = 0;

  try {
    // 1. Crown ceiling: 5 downward rays inside central scalp (`|dx| <= 2.4cm * s`).
    const crownHits: number[] = [];
    const crownStartY = Math.max(bodyMaxY + 0.25 * s, neckY + 0.45 * s);
    const downDir = new THREE.Vector3(0, -1, 0);
    const crownOffset = 0.024 * s;
    const crownOffsets: ReadonlyArray<readonly [number, number]> = [
      [0, 0],
      [-crownOffset, 0],
      [crownOffset, 0],
      [0, -crownOffset],
      [0, crownOffset],
    ];
    for (const [dx, dz] of crownOffsets) {
      ray.origin.set(centerX + dx, crownStartY, centerZ + dz);
      ray.direction.copy(downDir);
      const hits = bvh.raycast(ray, THREE.DoubleSide, 0, crownStartY - neckY);
      // `three-mesh-bvh` returns intersections in unsorted BVH order; pick the HIGHEST Y hit
      // so lower bangs/chin triangles can never masquerade as the hair crown ceiling.
      let topCrownY: number | null = null;
      for (const h of hits) {
        const hy = h.point.y;
        if (hy >= neckY + 0.14 * s && hy <= neckY + 0.34 * s) {
          if (topCrownY === null || hy > topCrownY) {
            topCrownY = hy;
          }
        }
      }
      if (topCrownY !== null) {
        crownHits.push(topCrownY);
        rayHits += 1;
      }
    }
    crownHits.sort((a, b) => a - b);
    const crownY = crownHits.length >= 2 ? percentile(crownHits, 0.75) : null;

    // 2. 9-ray front bangs & back-skull depth probe (`+Z -> -Z`).
    const frontHits: number[] = [];
    const backHits: number[] = [];
    const topBandY =
      crownY !== null ? Math.min(neckY + 0.21 * s, crownY - 0.015 * s) : neckY + 0.2 * s;
    const bandLo = neckY + 0.115 * s;
    const ys = [bandLo, bandLo + (topBandY - bandLo) * 0.5, Math.max(neckY + 0.15 * s, topBandY)];
    const xOffset = 0.036 * s;
    const xs = [centerX - xOffset, centerX, centerX + xOffset];
    const rayStartZ = centerZ + 0.36 * s;
    const backDir = new THREE.Vector3(0, 0, -1);

    for (const ry of ys) {
      for (const rx of xs) {
        ray.origin.set(rx, ry, rayStartZ);
        ray.direction.copy(backDir);
        const hits = bvh.raycast(ray, THREE.DoubleSide, 0, 0.72 * s);
        for (const h of hits) {
          const hz = h.point.z;
          if (hz >= centerZ + 0.034 * s && hz <= centerZ + 0.175 * s) {
            frontHits.push(hz);
            rayHits += 1;
          } else if (hz <= centerZ + 0.016 * s && hz >= centerZ - 0.16 * s) {
            backHits.push(hz);
            rayHits += 1;
          }
        }
      }
    }
    frontHits.sort((a, b) => a - b);
    backHits.sort((a, b) => a - b);
    // Use 25th percentile of front bangs hits (= inner side of bangs) so forehead never pokes through.
    const bangsFrontZ = frontHits.length >= 2 ? percentile(frontHits, 0.25) : null;
    const backSkullZ = backHits.length >= 2 ? percentile(backHits, 0.75) : null;

    // 3. Lateral inner temple cavity width (`±X` rays from mid-head).
    const leftDists: number[] = [];
    const rightDists: number[] = [];
    const templeYs = [neckY + 0.135 * s, neckY + 0.175 * s];
    const leftDir = new THREE.Vector3(-1, 0, 0);
    const rightDir = new THREE.Vector3(1, 0, 0);
    const templeNear = 0.048 * s;
    const templeFar = 0.145 * s;
    for (const ty of templeYs) {
      ray.origin.set(centerX, ty, centerZ + 0.015 * s);
      ray.direction.copy(leftDir);
      const lHit = bvh.raycastFirst(ray, THREE.DoubleSide, templeNear, templeFar);
      if (lHit) {
        leftDists.push(lHit.distance);
        rayHits += 1;
      }
      ray.origin.set(centerX, ty, centerZ + 0.015 * s);
      ray.direction.copy(rightDir);
      const rHit = bvh.raycastFirst(ray, THREE.DoubleSide, templeNear, templeFar);
      if (rHit) {
        rightDists.push(rHit.distance);
        rayHits += 1;
      }
    }
    const cavityWidthX =
      leftDists.length > 0 && rightDists.length > 0
        ? Math.min(...leftDists) + Math.min(...rightDists)
        : null;

    return { crownY, bangsFrontZ, backSkullZ, cavityWidthX, rayHits };
  } finally {
    geometry.dispose();
  }
}

/**
 * Refines an already-placed face mesh's canonical Y-up bounding box against a `HairCavityProbe`
 * so the face nests cleanly behind front bangs (`Zibai`), below the hair crown (`Keqing`/`Linnea`),
 * above the neck rim (`Barbara`), and in front of the back hair shell (`Anby`).
 */
export function computeBvhFaceRefinement(
  faceBounds: Bounds3,
  neckY: number,
  centerZ: number,
  probe: HairCavityProbe,
  faceWidthW?: number,
): BvhFaceRefinement {
  const s = computeWidthScale(faceWidthW ?? probe.cavityWidthX ?? CANONICAL_FACE_WIDTH_W);
  let extraScale = 1;
  const faceWidth = faceBounds.maxX - faceBounds.minX;
  if (
    probe.cavityWidthX !== null &&
    faceWidth > 0.04 * s &&
    faceWidth > probe.cavityWidthX * 0.96
  ) {
    extraScale = Math.max(0.84, (probe.cavityWidthX * 0.94) / faceWidth);
  }

  const faceMidY = (faceBounds.minY + faceBounds.maxY) * 0.5;
  const faceMidZ = (faceBounds.minZ + faceBounds.maxZ) * 0.5;
  const scaledMinY = faceMidY + (faceBounds.minY - faceMidY) * extraScale;
  const scaledMaxY = faceMidY + (faceBounds.maxY - faceMidY) * extraScale;
  const scaledMaxZ = faceMidZ + (faceBounds.maxZ - faceMidZ) * extraScale;

  let deltaY = 0;
  const crownClearance = 0.008 * s;
  // Cap bald forehead/scalp strictly beneath the hair crown ceiling (up to 18cm * s pullback when a
  // tall headpiece displaced initial alignment, clamped so chin never drops below neck rim).
  if (probe.crownY !== null && scaledMaxY > probe.crownY - crownClearance) {
    const maxSafeDrop = Math.max(0.065 * s, scaledMinY - (neckY - 0.02 * s));
    deltaY -= Math.min(0.18 * s, maxSafeDrop, scaledMaxY - (probe.crownY - crownClearance));
  }
  // Lift face if chin drooped too far below the anatomical neck rim (`Barbara`).
  const chinAfterCrown = scaledMinY + deltaY;
  const minAllowedChin = neckY - 0.016 * s;
  if (chinAfterCrown < minAllowedChin) {
    const wantedLift = Math.min(0.055 * s, minAllowedChin - chinAfterCrown);
    const crownHeadroom =
      probe.crownY !== null
        ? Math.max(0, probe.crownY - crownClearance - (scaledMaxY + deltaY))
        : wantedLift;
    deltaY += Math.min(wantedLift, crownHeadroom);
  }

  // Tuck forehead behind front bangs while staying strictly in front of the inner back hair.
  let deltaZ = 0;
  const minSafeFrontZ =
    probe.backSkullZ !== null
      ? Math.max(centerZ + 0.045 * s, probe.backSkullZ + 0.058 * s)
      : centerZ + 0.045 * s;
  const maxZStep = 0.055 * s;
  if (probe.bangsFrontZ !== null) {
    const desiredFrontZ = Math.max(minSafeFrontZ, probe.bangsFrontZ - 0.006 * s);
    if (scaledMaxZ > desiredFrontZ + 0.002 * s) {
      deltaZ = -Math.min(maxZStep, scaledMaxZ - desiredFrontZ);
    } else if (scaledMaxZ < minSafeFrontZ) {
      deltaZ = Math.min(maxZStep, minSafeFrontZ - scaledMaxZ);
    }
  } else if (scaledMaxZ < minSafeFrontZ) {
    deltaZ = Math.min(maxZStep, minSafeFrontZ - scaledMaxZ);
  }

  return {
    extraScale,
    deltaX: 0,
    deltaY,
    deltaZ,
    probe,
  };
}
