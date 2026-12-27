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

export interface NeckAnchor {
  neckY: number;
  shoulderY: number;
  centerX: number;
  centerZ: number;
}

/**
 * Locates the anatomical neck / face-cavity anchor from canonical Y-Up points.
 * Primary signal (real characters): centerline (`|x| < 0.09`) front-Z chest peak followed
 * 10–25 cm above by the throat / hollow-face recess and forehead/bangs rise — completely
 * immune to tall bunny ears, hats, and long side hair draping across the neck.
 * Secondary fallback (flat/synthetic bipeds): X-span shoulder-to-neck pinch.
 */
export function estimateAnatomicalNeckAnchor(
  points: ReadonlyArray<[number, number, number]>,
  bounds: Bounds3,
): NeckAnchor | null {
  if (points.length < 48 || bounds.height < 0.4) return null;

  // Exclude tall sparse headpieces / bunny ears / floating crowns (`Skirk` 1.90m, `Arlecchino`
  // 1.97m vs real crown 1.61..1.72m) ONLY when total height exceeds natural tall-lady stature
  // (`height > 1.82m`) and sparse headgear protrudes >= 18cm above the 97th percentile.
  let effectiveMaxY = bounds.maxY;
  if (bounds.height > 1.82) {
    const centralYs: number[] = [];
    for (let i = 0; i < points.length; i += 1) {
      const [x, y] = points[i]!;
      if (Math.abs(x) < 0.3) centralYs.push(y);
    }
    if (centralYs.length >= 64) {
      centralYs.sort((a, b) => a - b);
      const p97 = centralYs[Math.min(centralYs.length - 1, Math.floor(centralYs.length * 0.97))]!;
      if (p97 > bounds.minY + 1.2 && bounds.maxY - p97 >= 0.18) {
        effectiveMaxY = p97 + 0.03;
      }
    }
  }
  const refH = Math.min(effectiveMaxY - bounds.minY, 1.85);
  const yStart = bounds.minY + refH * 0.54;
  const yEnd = Math.min(effectiveMaxY - 0.02, bounds.minY + refH * 0.98);
  if (yEnd - yStart < 0.14) return null;

  const coreZs: number[] = [];
  for (let i = 0; i < points.length; i += 1) {
    const [x, y, z] = points[i]!;
    if (y >= yStart && y <= yEnd && Math.abs(x) < 0.24) {
      coreZs.push(z);
    }
  }
  if (coreZs.length < 32) return null;
  coreZs.sort((a, b) => a - b);
  const medianZ = coreZs[Math.floor(coreZs.length * 0.6)]!;
  const zBackCutoff = medianZ - 0.14;

  const step = 0.02;
  interface SliceInfo {
    y: number;
    xSpan: number;
    centerX: number;
    centerZ: number;
    centerZMax: number;
    centerCount: number;
    count: number;
  }
  const slices: SliceInfo[] = [];
  for (let y = yStart; y <= yEnd; y += step) {
    let minX = Infinity;
    let maxX = -Infinity;
    let sumX = 0;
    let sumZ = 0;
    let count = 0;
    let centerZMax = -Infinity;
    let centerCount = 0;
    for (let i = 0; i < points.length; i += 1) {
      const [x, py, z] = points[i]!;
      if (Math.abs(py - y) <= step * 0.65 && Math.abs(x) < 0.44 && z >= zBackCutoff) {
        if (x < minX) minX = x;
        if (x > maxX) maxX = x;
        sumX += x;
        sumZ += z;
        count += 1;
        if (Math.abs(x) < 0.09) {
          if (z > centerZMax) centerZMax = z;
          centerCount += 1;
        }
      }
    }
    if (count >= 6) {
      slices.push({
        y,
        xSpan: maxX - minX,
        centerX: sumX / count,
        centerZ: sumZ / count,
        centerZMax: centerCount >= 3 ? centerZMax : -Infinity,
        centerCount,
        count,
      });
    }
  }
  if (slices.length < 5) return null;

  // Primary strategy: centerline front-Z chest peak -> throat/face-cavity dip -> forehead/bangs rise.
  let chestPeak: SliceInfo | null = null;
  const chestLo = bounds.minY + refH * 0.56;
  const chestHi = bounds.minY + refH * 0.77;
  for (const s of slices) {
    if (s.y < chestLo || s.y > chestHi || s.centerCount < 4) continue;
    if (!chestPeak || s.centerZMax > chestPeak.centerZMax) {
      chestPeak = s;
    }
  }

  if (chestPeak) {
    let bestDip: SliceInfo | null = null;
    let bestDipScore = Infinity;
    for (const s of slices) {
      const dy = s.y - chestPeak.y;
      if (dy < 0.09 || dy > 0.24 || s.centerCount < 4) continue;
      // Reject sparse rear collar/hood slivers (`count < 24` above wide torso) when a well-supported
      // narrow neck cylinder exists (`Nekomata` y=1.15m xSpan=0.054m vs hood y=1.225m n=13).
      const sparsePenalty = s.count < 24 ? 0.06 : 0;
      // Combine centerline front recess with strong horizontal neck-pinch preference.
      const dipScore = s.centerZMax + s.xSpan * 0.65 + sparsePenalty;
      if (dipScore < bestDipScore) {
        bestDipScore = dipScore;
        bestDip = s;
      }
    }
    if (bestDip && chestPeak.centerZMax - bestDip.centerZMax >= 0.03) {
      let headPeakZ = -Infinity;
      let maxXSpanAbove = 0;
      for (const s of slices) {
        const dy = s.y - bestDip.y;
        if (dy >= 0.02 && dy <= 0.18 && s.xSpan > maxXSpanAbove) {
          maxXSpanAbove = s.xSpan;
        }
        if (dy >= 0.04 && dy <= 0.2 && s.centerCount >= 3 && s.centerZMax > headPeakZ) {
          headPeakZ = s.centerZMax;
        }
      }
      // Guard against waist/underbust false-positives on headless body-only mods (e.g. ZZMI Lucy):
      // a waist widens sharply into shoulders/arms (`xSpan >= 0.32m`, strictly wider than the hip
      // "chestPeak" below it), whereas a real head/hair dome above a neck stays narrower than shoulders.
      const widensIntoShoulders = maxXSpanAbove >= 0.34 && maxXSpanAbove > chestPeak.xSpan * 1.25;
      if (headPeakZ - bestDip.centerZMax >= 0.02 && !widensIntoShoulders) {
        return {
          neckY: bestDip.y,
          shoulderY: chestPeak.y + 0.06,
          centerX: Math.abs(bestDip.centerX) < 0.03 ? 0 : bestDip.centerX,
          centerZ: bestDip.centerZ,
        };
      }
    }
  }

  // Fallback strategy (flat-chest / synthetic bipeds): wide shoulders -> narrow neck pinch -> wider head.
  let peakShoulderSpan = 0;
  for (const s of slices) {
    if (s.y >= bounds.minY + refH * 0.58 && s.y <= bounds.minY + refH * 0.86) {
      if (s.xSpan > peakShoulderSpan) peakShoulderSpan = s.xSpan;
    }
  }
  if (peakShoulderSpan < 0.24) return null;

  const shoulderThreshold = Math.max(0.26, peakShoulderSpan * 0.56);
  let shoulderIdx = -1;
  for (let i = slices.length - 1; i >= 0; i -= 1) {
    const s = slices[i]!;
    if (s.y > bounds.minY + refH * 0.86 || s.y < bounds.minY + refH * 0.6) continue;
    if (s.xSpan >= shoulderThreshold) {
      shoulderIdx = i;
      break;
    }
  }
  if (shoulderIdx < 0) return null;
  const shoulderSlice = slices[shoulderIdx]!;

  let bestNeck: SliceInfo | null = null;
  for (let i = shoulderIdx + 1; i < slices.length; i += 1) {
    const s = slices[i]!;
    const dy = s.y - shoulderSlice.y;
    if (dy < 0.015) continue;
    if (dy > 0.125) break;
    if (!bestNeck || s.xSpan < bestNeck.xSpan - 0.005) {
      bestNeck = s;
    }
  }
  if (!bestNeck || bestNeck.xSpan > shoulderSlice.xSpan * 0.82) return null;

  let hasHeadAbove = false;
  let maxXSpanAboveNeck = 0;
  for (let i = shoulderIdx + 1; i < slices.length; i += 1) {
    const a = slices[i]!;
    if (a.y > bestNeck.y + 0.025 && a.y <= bestNeck.y + 0.22) {
      if (a.xSpan > maxXSpanAboveNeck) maxXSpanAboveNeck = a.xSpan;
      if (a.xSpan >= Math.max(0.11, bestNeck.xSpan * 1.02)) {
        hasHeadAbove = true;
      }
    }
  }
  // Reject waist false-positives where wide shoulders (`>= 0.32m`, strictly wider than the
  // hip slice below) expand above `bestNeck` (e.g. ZZMI Lucy headless body).
  const fallbackWidensIntoShoulders =
    maxXSpanAboveNeck >= 0.32 &&
    maxXSpanAboveNeck > shoulderSlice.xSpan * 1.15 &&
    maxXSpanAboveNeck > bestNeck.xSpan * 1.5;
  if (!hasHeadAbove || fallbackWidensIntoShoulders) return null;

  return {
    neckY: bestNeck.y,
    shoulderY: shoulderSlice.y,
    centerX: Math.abs(bestNeck.centerX) < 0.03 ? 0 : bestNeck.centerX,
    centerZ: bestNeck.centerZ,
  };
}

export function collectSampledCanonicalPoints(
  meshes: ReadonlyArray<{ positions: Float32Array; upAxis?: 'y' | 'z' }>,
  maxPoints = 6000,
): Array<[number, number, number]> {
  let totalVerts = 0;
  for (const m of meshes) totalVerts += Math.floor(m.positions.length / 3);
  const stride = Math.max(1, Math.floor(totalVerts / maxPoints));
  const out: Array<[number, number, number]> = [];
  let cursor = 0;
  for (const m of meshes) {
    const pos = m.positions;
    const up = m.upAxis ?? 'y';
    const vCount = Math.floor(pos.length / 3);
    for (let i = 0; i < vCount; i += 1) {
      if (cursor % stride === 0) {
        const [x, y, z] = toCanonical(pos[i * 3]!, pos[i * 3 + 1]!, pos[i * 3 + 2]!, up);
        if (Number.isFinite(x) && Number.isFinite(y) && Number.isFinite(z)) {
          out.push([x, y, z]);
        }
      }
      cursor += 1;
    }
  }
  return out;
}

export function collectSampledFbxPoints(
  meshes: ReadonlyArray<ThreeTypes.Mesh>,
  scaleFactor: number,
  THREE: typeof ThreeTypes,
  maxPoints = 6000,
): Array<[number, number, number]> {
  let totalVerts = 0;
  for (const mesh of meshes) {
    const pos = mesh.geometry.getAttribute('position');
    if (pos) totalVerts += pos.count;
  }
  const stride = Math.max(1, Math.floor(totalVerts / maxPoints));
  const v = new THREE.Vector3();
  const out: Array<[number, number, number]> = [];
  let cursor = 0;
  for (const mesh of meshes) {
    const pos = mesh.geometry.getAttribute('position');
    if (!pos) continue;
    for (let i = 0; i < pos.count; i += 1) {
      if (cursor % stride === 0) {
        v.fromBufferAttribute(pos, i).applyMatrix4(mesh.matrixWorld);
        out.push([v.x * scaleFactor, v.y * scaleFactor, v.z * scaleFactor]);
      }
      cursor += 1;
    }
  }
  return out;
}

export function computeCanonicalAabb(
  meshes: ReadonlyArray<{ positions: Float32Array; upAxis?: 'y' | 'z' }>,
  defaultUpAxis: 'y' | 'z' = 'y',
): Bounds3 | null {
  let minX = Infinity;
  let minY = Infinity;
  let minZ = Infinity;
  let maxX = -Infinity;
  let maxY = -Infinity;
  let maxZ = -Infinity;
  for (const mesh of meshes) {
    const pos = mesh.positions;
    const isZUp = (mesh.upAxis ?? defaultUpAxis) === 'z';
    for (let i = 0; i < pos.length; i += 3) {
      const ox = pos[i]!;
      const oy = pos[i + 1]!;
      const oz = pos[i + 2]!;
      const x = ox;
      const y = isZUp ? oz : oy;
      const z = isZUp ? -oy : oz;
      if (!Number.isFinite(x) || !Number.isFinite(y) || !Number.isFinite(z)) continue;
      if (x < minX) minX = x;
      if (y < minY) minY = y;
      if (z < minZ) minZ = z;
      if (x > maxX) maxX = x;
      if (y > maxY) maxY = y;
      if (z > maxZ) maxZ = z;
    }
  }
  if (!Number.isFinite(minY)) return null;
  return { minX, minY, minZ, maxX, maxY, maxZ, height: maxY - minY };
}
