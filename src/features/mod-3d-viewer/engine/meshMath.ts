import type * as ThreeTypes from 'three';

export interface Bounds3 {
  minX: number;
  minY: number;
  minZ: number;
  maxX: number;
  maxY: number;
  maxZ: number;
  height: number;
}

export const HEAD_SLICE_RATIO = 0.85;
export const EXCLUDE_FBX_EFFECT_RE = /eyestar|effectmesh|cloak|shadow|blush/i;
export const BODY_SUBMESH_RE = /^body$/i;

export function toCanonical(
  x: number,
  y: number,
  z: number,
  upAxis: 'y' | 'z',
): [number, number, number] {
  return upAxis === 'z' ? [x, z, -y] : [x, y, z];
}

export function fromCanonical(
  x: number,
  y: number,
  z: number,
  upAxis: 'y' | 'z',
): [number, number, number] {
  return upAxis === 'z' ? [x, -z, y] : [x, y, z];
}

export function smoothstep(edge0: number, edge1: number, x: number): number {
  if (Math.abs(edge1 - edge0) < 1e-6) return 0;
  const t = Math.max(0, Math.min(1, (x - edge0) / (edge1 - edge0)));
  return t * t * (3 - 2 * t);
}

export function wendlandC2(r: number): number {
  if (r >= 1) return 0;
  const t = Math.max(0, 1 - r);
  const t2 = t * t;
  return t2 * t2 * (4 * r + 1);
}

export function computeBindPoseBounds(
  meshes: ReadonlyArray<ThreeTypes.Mesh>,
  THREE: typeof ThreeTypes,
): Bounds3 | null {
  let minX = Infinity;
  let minY = Infinity;
  let minZ = Infinity;
  let maxX = -Infinity;
  let maxY = -Infinity;
  let maxZ = -Infinity;
  const v = new THREE.Vector3();
  for (const mesh of meshes) {
    const pos = mesh.geometry.getAttribute('position');
    if (!pos) continue;
    for (let i = 0; i < pos.count; i += 1) {
      v.fromBufferAttribute(pos, i).applyMatrix4(mesh.matrixWorld);
      if (v.x < minX) minX = v.x;
      if (v.y < minY) minY = v.y;
      if (v.z < minZ) minZ = v.z;
      if (v.x > maxX) maxX = v.x;
      if (v.y > maxY) maxY = v.y;
      if (v.z > maxZ) maxZ = v.z;
    }
  }
  if (!Number.isFinite(minY)) return null;
  return { minX, minY, minZ, maxX, maxY, maxZ, height: maxY - minY };
}

export function sampleHeadPointsFromPositions(
  meshes: ReadonlyArray<{ positions: Float32Array; upAxis?: 'y' | 'z' }>,
  bounds: Bounds3,
  maxSamples = 160,
): Array<[number, number, number]> {
  const yCutoff = bounds.minY + bounds.height * HEAD_SLICE_RATIO;
  const all: Array<[number, number, number]> = [];
  for (const mesh of meshes) {
    const pos = mesh.positions;
    const up = mesh.upAxis ?? 'y';
    for (let i = 0; i < pos.length; i += 3) {
      const [x, y, z] = toCanonical(pos[i]!, pos[i + 1]!, pos[i + 2]!, up);
      if (y >= yCutoff) {
        all.push([x, y, z]);
      }
    }
  }
  if (all.length <= maxSamples) return all;
  const step = Math.ceil(all.length / maxSamples);
  const sampled: Array<[number, number, number]> = [];
  for (let i = 0; i < all.length; i += step) sampled.push(all[i]!);
  return sampled;
}

export function sampleFbxHeadPoints(
  meshes: ReadonlyArray<ThreeTypes.Mesh>,
  bounds: Bounds3,
  scaleFactor: number,
  THREE: typeof ThreeTypes,
  maxSamples = 260,
): Array<[number, number, number]> {
  const yCutoff = bounds.minY + bounds.height * HEAD_SLICE_RATIO;
  const v = new THREE.Vector3();
  const all: Array<[number, number, number]> = [];
  for (const mesh of meshes) {
    const pos = mesh.geometry.getAttribute('position');
    if (!pos) continue;
    for (let i = 0; i < pos.count; i += 1) {
      v.fromBufferAttribute(pos, i).applyMatrix4(mesh.matrixWorld);
      if (v.y >= yCutoff) {
        all.push([v.x * scaleFactor, v.y * scaleFactor, v.z * scaleFactor]);
      }
    }
  }
  if (all.length <= maxSamples) return all;
  const step = Math.ceil(all.length / maxSamples);
  const sampled: Array<[number, number, number]> = [];
  for (let i = 0; i < all.length; i += step) sampled.push(all[i]!);
  return sampled;
}

export function computePointsCenter(
  points: ReadonlyArray<[number, number, number]>,
): [number, number, number] {
  if (points.length === 0) return [0, 0, 0];
  let sx = 0;
  let sy = 0;
  let sz = 0;
  for (const [x, y, z] of points) {
    sx += x;
    sy += y;
    sz += z;
  }
  const inv = 1 / points.length;
  return [sx * inv, sy * inv, sz * inv];
}

export function shouldMirrorX(
  modHead: ReadonlyArray<[number, number, number]>,
  fbxHead: ReadonlyArray<[number, number, number]>,
): boolean {
  if (modHead.length < 12 || fbxHead.length < 12) return false;
  const avgNearest = (flipX: boolean): number => {
    let sum = 0;
    for (const [mx, my, mz] of modHead) {
      let best = Infinity;
      for (const [fx, fy, fz] of fbxHead) {
        const dx = mx - (flipX ? -fx : fx);
        const dy = my - fy;
        const dz = mz - fz;
        const d = dx * dx + dy * dy + dz * dz;
        if (d < best) best = d;
      }
      sum += Math.sqrt(best);
    }
    return sum / modHead.length;
  };
  return avgNearest(true) < avgNearest(false) * 0.85;
}

export interface FbxAlignmentTransform {
  scaleFactor: number;
  flipX: boolean;
  offsetX: number;
  offsetY: number;
  offsetZ: number;
}

/**
 * Computes an exact bind-pose alignment transform between an FBX character dump
 * (ignoring posed SkinnedMesh matrices & cloak/effect submeshes) and a target mod's bounds.
 */
export function resolveFbxToModTransform(
  refMeshes: ReadonlyArray<ThreeTypes.Mesh>,
  modMeshes: ReadonlyArray<{ positions: Float32Array; upAxis?: 'y' | 'z' }>,
  modBounds: Bounds3 | null,
  THREE: typeof ThreeTypes,
): FbxAlignmentTransform {
  const fbxRefBounds = computeBindPoseBounds(refMeshes, THREE);
  let scaleFactor = fbxRefBounds && fbxRefBounds.height > 20 ? 0.01 : 1;
  let flipX = false;
  let offsetX = 0;
  let offsetY = 0;
  let offsetZ = 0;

  if (
    fbxRefBounds &&
    modBounds &&
    fbxRefBounds.height * scaleFactor > 0.001 &&
    modBounds.height > 0.001
  ) {
    const scaledH = fbxRefBounds.height * scaleFactor;
    const scaledMinY = fbxRefBounds.minY * scaleFactor;
    const scaledMaxY = fbxRefBounds.maxY * scaleFactor;
    const heightDiffRatio = Math.abs(scaledH - modBounds.height) / modBounds.height;
    const exactMatch =
      heightDiffRatio < 0.08 &&
      Math.abs(scaledMinY - modBounds.minY) < 0.06 &&
      Math.abs(scaledMaxY - modBounds.maxY) < 0.06;
    // Standing characters with tall hats, bunny ears, horns, or ahoge share the same
    // foot plane and scale; stretching to modBounds.maxY pushes the FBX face upward.
    const footAnchoredWithHeadgear =
      Math.abs(scaledMinY - modBounds.minY) < 0.1 &&
      modBounds.maxY >= scaledMaxY - 0.1 &&
      modBounds.maxY <= scaledMaxY + 0.55;
    const yMatched = exactMatch || footAnchoredWithHeadgear;

    const headBandBounds = yMatched
      ? {
          minX: modBounds.minX,
          minY: scaledMinY,
          minZ: modBounds.minZ,
          maxX: modBounds.maxX,
          maxY: scaledMaxY,
          maxZ: modBounds.maxZ,
          height: scaledH,
        }
      : modBounds;
    const modHead = sampleHeadPointsFromPositions(modMeshes, headBandBounds);
    const fbxHead = sampleFbxHeadPoints(refMeshes, fbxRefBounds, scaleFactor, THREE);

    if (yMatched) {
      flipX = shouldMirrorX(modHead, fbxHead);
    } else {
      const ratio = modBounds.height / scaledH;
      if (ratio > 0.25 && ratio < 4) {
        scaleFactor *= ratio;
      }
      const rescaledFbxHead = sampleFbxHeadPoints(refMeshes, fbxRefBounds, scaleFactor, THREE);
      flipX = shouldMirrorX(modHead, rescaledFbxHead);
      const modHeadCenter = computePointsCenter(modHead);
      const fbxHeadCenter = computePointsCenter(
        flipX
          ? rescaledFbxHead.map(([x, y, z]) => [-x, y, z] as [number, number, number])
          : rescaledFbxHead,
      );
      offsetX = modHeadCenter[0] - fbxHeadCenter[0];
      offsetY = modBounds.maxY - fbxRefBounds.maxY * scaleFactor;
      offsetZ = modHeadCenter[2] - fbxHeadCenter[2];
    }
  }

  return { scaleFactor, flipX, offsetX, offsetY, offsetZ };
}
