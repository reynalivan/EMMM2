import type * as ThreeTypes from 'three';
import {
  computeBvhFaceRefinement,
  probeHairCavityWithBvh,
  type HeadMeshLike,
} from './faceNestingBvh';
import { estimateFaceWidthW, type HeadAnchorLike } from './headFrame';
import {
  collectSampledCanonicalPoints,
  computeCanonicalAabb,
  estimateAnatomicalNeckAnchor,
  fromCanonical,
  sampleHeadPointsFromPositions,
  shouldMirrorX,
  toCanonical,
  type Bounds3,
} from './meshMath';
import type { ParsedMeshInput } from './webGpuEngineTypes';

export interface FaceRigAnchor {
  /** Canonical Y-up meters of the neck joint (`Bip001_Neck` from FBX skeleton, or template base). */
  neckPos: readonly [number, number, number];
  /** Canonical Y-up meters of the head joint (`Bip001_Head` or face center). */
  headPos: readonly [number, number, number];
  /** Canonical Y-up foot baseline of the source rig (`0` for standard HoYo FBX rigs). */
  footY: number;
  /** Shoulder clavicle distance when read from an FBX skeleton, else null. */
  clavicleSpan: number | null;
  /** Unplaced canonical Y-up AABB of the extracted face meshes. */
  faceBounds: Bounds3;
  /** Canonical head-band points of the source rig for X-mirror disambiguation. */
  mirrorProbePoints: ReadonlyArray<readonly [number, number, number]>;
  /** True when `neckPos`/`headPos` came directly from skeleton `THREE.Bone` world positions. */
  hasSkeletonBones: boolean;
}

export interface FaceSource {
  kind: 'fbx' | 'template';
  /** Face meshes pre-normalized into canonical Y-up meters. */
  meshes: ParsedMeshInput[];
  rigAnchor: FaceRigAnchor;
}

export interface FacePlacementResult {
  meshes: ParsedMeshInput[];
  placedFaceBounds: Bounds3;
  appliedTransform: {
    scale: number;
    flipX: boolean;
    offset: readonly [number, number, number];
    usedBvhRefinement: boolean;
  };
}

interface ResolvedTargetAnchor {
  neckCenter: readonly [number, number, number];
  neckRadius: number | null;
  crownY: number;
  footY: number;
  faceWidthW: number;
  isHeadless: boolean;
  hasWideFloatingHairCap: boolean;
  bangsFrontZ: number | null;
}

function isExternalFaceMeshId(id?: string): boolean {
  if (!id) return false;
  return (
    id.startsWith('baseasset-zzmi-template-') ||
    id.startsWith('baseasset-efmi-template-') ||
    id.startsWith('fbx-face-fill-')
  );
}

function filterCorePoints(
  pts: ReadonlyArray<readonly [number, number, number]>,
): Array<[number, number, number]> {
  const xFiltered = pts.filter(([x]) => Math.abs(x) < 0.26);
  const xBase = xFiltered.length >= 64 ? xFiltered : pts;

  let prelimMaxY = -Infinity;
  const prelimZs: number[] = [];
  for (let i = 0; i < xBase.length; i += 1) {
    const [, y, z] = xBase[i]!;
    if (y > prelimMaxY) prelimMaxY = y;
    if (y >= -0.15) prelimZs.push(z);
  }
  prelimZs.sort((a, b) => a - b);
  const medianCoreZ = prelimZs.length >= 16 ? prelimZs[Math.floor(prelimZs.length * 0.6)]! : 0;

  const filtered: Array<[number, number, number]> = [];
  for (let i = 0; i < xBase.length; i += 1) {
    const [x, y, z] = xBase[i]!;
    if (prelimMaxY > 0.7 && y < -0.15) continue;
    if (prelimZs.length >= 16 && z < medianCoreZ - 0.22) continue;
    filtered.push([x, y, z]);
  }
  return filtered.length >= 64
    ? filtered
    : xBase.map(([x, y, z]) => [x, y, z] as [number, number, number]);
}

function detectNeckAndHeadlessFallback(
  activeModMeshes: readonly HeadMeshLike[],
  upAxis: 'y' | 'z',
): ResolvedTargetAnchor | null {
  const rawBody = activeModMeshes.filter((m) => !isExternalFaceMeshId(m.id));
  if (rawBody.length === 0) return null;

  const sampled = collectSampledCanonicalPoints(
    rawBody.map((m) => ({ positions: m.positions, upAxis })),
    8000,
  );
  if (sampled.length < 12) return null;

  const corePts = filterCorePoints(sampled);
  let minX = Infinity;
  let minY = Infinity;
  let minZ = Infinity;
  let maxX = -Infinity;
  let maxY = -Infinity;
  let maxZ = -Infinity;
  const coreZs: number[] = [];
  for (const [x, y, z] of corePts) {
    if (x < minX) minX = x;
    if (y < minY) minY = y;
    if (z < minZ) minZ = z;
    if (x > maxX) maxX = x;
    if (y > maxY) maxY = y;
    if (z > maxZ) maxZ = z;
    coreZs.push(z);
  }
  coreZs.sort((a, b) => a - b);
  const medZ = coreZs[Math.floor(coreZs.length * 0.6)] ?? 0;
  const coreBounds: Bounds3 = {
    minX,
    minY,
    minZ,
    maxX,
    maxY,
    maxZ,
    height: maxY - minY,
  };
  if (coreBounds.height < 0.35) return null;

  // Compute central top excluding sparse rear hoods/bunny ears.
  const centerYs = corePts
    .filter(([x, , z]) => Math.abs(x) < 0.11 && z >= medZ - 0.16)
    .map(([, y]) => y)
    .sort((a, b) => a - b);
  const centerTopY =
    centerYs.length >= 16 ? centerYs[Math.floor(centerYs.length * 0.98)]! : coreBounds.maxY;

  const est = estimateAnatomicalNeckAnchor(corePts, coreBounds);
  if (est) {
    const aboveCount = corePts.filter(
      ([x, y, z]) =>
        Math.abs(x - est.centerX) <= 0.16 &&
        Math.abs(z - est.centerZ) <= 0.2 &&
        y >= est.neckY + 0.09,
    ).length;
    const isHeadless = aboveCount < 24;
    const crownYs = corePts
      .filter(
        ([x, y, z]) =>
          Math.abs(x - est.centerX) <= 0.115 &&
          Math.abs(z - est.centerZ) <= 0.15 &&
          y >= est.neckY + 0.1 &&
          y <= est.neckY + 0.34,
      )
      .map(([, y]) => y)
      .sort((a, b) => a - b);
    const crownY = isHeadless
      ? est.neckY + 0.225
      : crownYs.length >= 16
        ? Math.max(
            est.neckY + 0.175,
            Math.min(est.neckY + 0.285, crownYs[Math.floor(crownYs.length * 0.94)]!),
          )
        : Math.min(est.neckY + 0.24, Math.max(est.neckY + 0.18, centerTopY));
    const bangsZs = corePts
      .filter(
        ([x, y]) =>
          Math.abs(x - est.centerX) <= 0.06 && y >= est.neckY + 0.08 && y <= crownY - 0.01,
      )
      .map(([, , z]) => z)
      .sort((a, b) => a - b);
    const bangsFrontZ = bangsZs.length >= 6 ? bangsZs[Math.floor(bangsZs.length * 0.92)]! : null;
    const anatHeight = Math.min(coreBounds.height, 1.85);
    return {
      neckCenter: [est.centerX, est.neckY, est.centerZ],
      neckRadius: null,
      crownY,
      footY: coreBounds.minY,
      faceWidthW: estimateFaceWidthW({ anatHeight }),
      isHeadless,
      hasWideFloatingHairCap: false,
      bangsFrontZ,
    };
  }

  // No clear shoulder-to-neck pinch (either a true headless body ending at a narrow neck rim,
  // a body with a sparse rear hood above a dense neck rim, or a haired dome/floating hair cap).
  const topBandMinY = centerTopY - 0.055;
  const topXs: number[] = [];
  const topZs: number[] = [];
  const bangsZs: number[] = [];
  let sumX = 0;
  let sumZ = 0;
  let topCount = 0;
  for (const [x, y, z] of corePts) {
    if (Math.abs(x) < 0.14) {
      if (y >= topBandMinY && y <= centerTopY + 0.03) {
        topXs.push(x);
        topZs.push(z);
        sumX += x;
        sumZ += z;
        topCount += 1;
      }
      if (Math.abs(x) < 0.055 && y >= centerTopY - 0.18 && y <= centerTopY - 0.03) {
        bangsZs.push(z);
      }
    }
  }
  topXs.sort((a, b) => a - b);
  topZs.sort((a, b) => a - b);
  bangsZs.sort((a, b) => a - b);
  const topXSpan =
    topXs.length >= 8
      ? topXs[Math.floor(topXs.length * 0.94)]! - topXs[Math.floor(topXs.length * 0.06)]!
      : 0;
  const topZSpan =
    topZs.length >= 8
      ? topZs[Math.floor(topZs.length * 0.94)]! - topZs[Math.floor(topZs.length * 0.06)]!
      : 0;
  const rawCenterX = topCount > 0 ? sumX / topCount : (minX + maxX) * 0.5;
  const centerX = Math.abs(rawCenterX) < 0.03 ? 0 : rawCenterX;
  const centerZ = topCount > 0 ? sumZ / topCount : (minZ + maxZ) * 0.5;
  const bangsFrontZ = bangsZs.length >= 6 ? bangsZs[Math.floor(bangsZs.length * 0.92)]! : null;

  // Check for a denser narrow neck rim directly beneath a sparse WIDER rear hood (`Nekomata` hood).
  // Never step down when the top 5.5cm band is ALREADY a narrow neck cylinder (`topXSpan < 0.085`, e.g. `Lucy`)!
  let denseNeckY = centerTopY;
  let denseNeckZ = centerZ;
  if (topCount < 28 && topXSpan >= 0.085) {
    const subYs = corePts
      .filter(
        ([x, y, z]) =>
          Math.abs(x) < 0.06 &&
          y >= centerTopY - 0.14 &&
          y <= centerTopY - 0.02 &&
          z >= medZ - 0.08,
      )
      .map(([, y, z]) => [y, z] as const);
    if (subYs.length >= 16) {
      const sortedSubY = subYs.map(([y]) => y).sort((a, b) => a - b);
      denseNeckY = sortedSubY[Math.floor(sortedSubY.length * 0.92)]!;
      const sortedSubZ = subYs.map(([, z]) => z).sort((a, b) => a - b);
      denseNeckZ = sortedSubZ[Math.floor(sortedSubZ.length * 0.5)]!;
    }
  }

  // Detect floating hair-cap mods with an empty torso gap below the top hair shell (`Ellen` swimsuit+hair).
  let capPts = 0;
  let gapPts = 0;
  for (const [x, y] of corePts) {
    if (Math.abs(x) > 0.14) continue;
    if (y >= centerTopY - 0.2 && y <= centerTopY + 0.04) capPts += 1;
    else if (y >= centerTopY - 0.36 && y < centerTopY - 0.22) gapPts += 1;
  }
  const hasEmptyTorsoGap = capPts >= 20 && gapPts < 6;

  // Distinguish wide haired dome (or floating hair cap) from narrow headless neck rim.
  const isWideHairedDome =
    hasEmptyTorsoGap || (topCount >= 24 && (topXSpan >= 0.135 || topZSpan >= 0.135));
  if (isWideHairedDome) {
    const neckY = centerTopY - 0.21;
    return {
      neckCenter: [centerX, neckY, centerZ],
      neckRadius: null,
      crownY: centerTopY,
      footY: coreBounds.minY,
      faceWidthW: estimateFaceWidthW({ anatHeight: Math.min(coreBounds.height, 1.85) }),
      isHeadless: false,
      hasWideFloatingHairCap: true,
      bangsFrontZ,
    };
  }

  const neckY = denseNeckY;
  return {
    neckCenter: [centerX, neckY, denseNeckZ],
    neckRadius: null,
    crownY: neckY + 0.225,
    footY: coreBounds.minY,
    faceWidthW: estimateFaceWidthW({
      anatHeight: Math.min(Math.max(neckY - coreBounds.minY, 0.55) / 0.84, 1.85),
    }),
    isHeadless: true,
    hasWideFloatingHairCap: false,
    bangsFrontZ: null,
  };
}

function resolveTargetAnchor(
  headAnchor: HeadAnchorLike | null | undefined,
  activeModMeshes: readonly HeadMeshLike[],
  upAxis: 'y' | 'z',
): ResolvedTargetAnchor | null {
  if (headAnchor) {
    const rawBody = activeModMeshes.filter((m) => !isExternalFaceMeshId(m.id));
    const bodyBounds = computeCanonicalAabb(rawBody, upAxis);
    const footY = bodyBounds && bodyBounds.minY > -0.15 ? bodyBounds.minY : 0;
    const [nx, ny, nz] = headAnchor.neck_center;
    let aboveNeckVerts = 0;
    const bangsZs: number[] = [];
    for (const m of rawBody) {
      const pos = m.positions;
      const vc = Math.floor(pos.length / 3);
      const step = Math.max(1, Math.floor(vc / 2000));
      for (let i = 0; i < vc; i += step) {
        const [x, y, z] = toCanonical(pos[i * 3]!, pos[i * 3 + 1]!, pos[i * 3 + 2]!, upAxis);
        if (!Number.isFinite(x) || !Number.isFinite(y) || !Number.isFinite(z)) continue;
        if (Math.abs(x - nx) <= 0.16 && Math.abs(z - nz) <= 0.2 && y >= ny + 0.09) {
          aboveNeckVerts += 1;
        }
        if (Math.abs(x - nx) <= 0.06 && y >= ny + 0.08 && y <= headAnchor.crown_y - 0.01) {
          bangsZs.push(z);
        }
      }
    }
    bangsZs.sort((a, b) => a - b);
    const isHeadless = aboveNeckVerts < 24;
    return {
      neckCenter: headAnchor.neck_center,
      neckRadius: headAnchor.neck_radius,
      crownY: headAnchor.crown_y,
      footY,
      faceWidthW: headAnchor.face_width_w,
      isHeadless,
      hasWideFloatingHairCap: false,
      bangsFrontZ: bangsZs.length >= 6 ? bangsZs[Math.floor(bangsZs.length * 0.92)]! : null,
    };
  }
  return detectNeckAndHeadlessFallback(activeModMeshes, upAxis);
}

/**
 * Pure adapter wrapping ZZMI / cross-mod template face draws into a canonical Y-up `FaceSource`
 * without mutating the caller's cached buffers.
 */
export function createTemplateFaceSource(
  faceMeshes: readonly ParsedMeshInput[],
  upAxis: 'y' | 'z',
): FaceSource | null {
  if (faceMeshes.length === 0) return null;

  const canonicalMeshes: ParsedMeshInput[] = faceMeshes.map((m) => {
    const src = m.positions;
    const positions = new Float32Array(src.length);
    for (let i = 0; i < src.length; i += 3) {
      const [cx, cy, cz] = toCanonical(src[i]!, src[i + 1]!, src[i + 2]!, upAxis);
      positions[i] = cx;
      positions[i + 1] = cy;
      positions[i + 2] = cz;
    }
    let normals: Float32Array | null = null;
    if (m.normals) {
      normals = new Float32Array(m.normals.length);
      for (let i = 0; i < m.normals.length; i += 3) {
        const [nx, ny, nz] = toCanonical(
          m.normals[i]!,
          m.normals[i + 1]!,
          m.normals[i + 2]!,
          upAxis,
        );
        normals[i] = nx;
        normals[i + 1] = ny;
        normals[i + 2] = nz;
      }
    }
    return { ...m, positions, normals };
  });

  const faceBounds = computeCanonicalAabb(canonicalMeshes, 'y');
  if (!faceBounds || faceBounds.height < 0.04) return null;

  const midX = (faceBounds.minX + faceBounds.maxX) * 0.5;
  const midY = (faceBounds.minY + faceBounds.maxY) * 0.5;
  const midZ = (faceBounds.minZ + faceBounds.maxZ) * 0.5;

  return {
    kind: 'template',
    meshes: canonicalMeshes,
    rigAnchor: {
      neckPos: [midX, faceBounds.minY - 0.014, faceBounds.minZ + 0.006],
      headPos: [midX, midY, midZ],
      footY: 0,
      clavicleSpan: null,
      faceBounds,
      mirrorProbePoints: [],
      hasSkeletonBones: false,
    },
  };
}

/**
 * Single authoritative face placement deep module unifying BOTH GIMI skeleton-anchored FBX faces
 * and ZZMI / cross-mod template faces:
 *
 * 1. **Stage 1 (Rig-to-Anchor Similarity Registration)**: aligns `source.rigAnchor` onto Rust's
 *    `headAnchor` (exact 1:1 on matched HoYo rigs; neck-anchored gentle anime scale on
 *    cross-archetype & headless mods; X-mirror disambiguation + triangle winding flip).
 * 2. **Stage 2 (Active-Only BVH Cavity Nesting)**: runs a single `three-mesh-bvh` clearance pass
 *    against strictly active mod hair/head triangles while enforcing hard crown-ceiling and
 *    chin-above-neck anatomical bounds.
 *
 * Never mutates input meshes.
 */
export function placeFaceMeshes(
  source: FaceSource,
  headAnchor: HeadAnchorLike | null | undefined,
  activeModMeshes: readonly HeadMeshLike[],
  upAxis: 'y' | 'z',
  THREE: typeof ThreeTypes,
): FacePlacementResult {
  const srcBounds = source.rigAnchor.faceBounds;
  const rawBody = activeModMeshes.filter((m) => !isExternalFaceMeshId(m.id));
  const target = resolveTargetAnchor(headAnchor, rawBody, upAxis);

  let scale = 1;
  let flipX = false;
  let offsetX = 0;
  let offsetY = 0;
  let offsetZ = 0;
  let isNativeOneToOne = false;
  const isEfmiTemplate =
    source.kind === 'template' &&
    source.meshes.some((m) => m.id?.startsWith('baseasset-efmi-template-'));

  if (target) {
    const [tx, ty, tz] = target.neckCenter;
    const [snx, sny, snz] = source.rigAnchor.neckPos;

    if (source.kind === 'fbx') {
      // Rust's `HeadAnchor.neck_center[1]` sits anywhere along the anatomical neck band between
      // `Bip001_Neck` (`1.254m` on Girl, `1.433m` on Lady) and `FBX Face.minY` (`1.298m` / `1.473m`).
      // Match the full native collar range so `Barbara` (`1.269`), `Aloy` (`1.252`), and `Zhongli`
      // (`1.604`) stay exact 1:1 without downward drift, while tall heels (`Skirk` `1.344`) still shift.
      const useRimLandmark = Boolean(headAnchor && source.rigAnchor.hasSkeletonBones);
      const srcAnchorY = useRimLandmark ? srcBounds.minY : sny;
      const neckDiffY = Math.abs(ty - srcAnchorY);
      const sameArchetype = neckDiffY <= 0.055;
      const neckLo = Math.min(sny, srcBounds.minY) - 0.022;
      const neckHi = Math.max(sny, srcBounds.minY) + 0.025;
      const headDeltaY = headAnchor?.head_center
        ? Math.abs(headAnchor.head_center[1] - source.rigAnchor.headPos[1])
        : 0;
      isNativeOneToOne = useRimLandmark && ty >= neckLo && ty <= neckHi && headDeltaY <= 0.06;

      if (source.rigAnchor.mirrorProbePoints.length >= 8 && rawBody.length > 0) {
        // `sampleHeadPointsFromPositions` slices above `minY + height * HEAD_SLICE_RATIO (0.85)`.
        // Pass full foot-to-crown anatomical bounds so the cutoff lands cleanly at neck level!
        const headBandHeight = Math.max(0.4, target.crownY - target.footY);
        const modHeadBand: Bounds3 = {
          minX: tx - 0.25,
          maxX: tx + 0.25,
          minY: target.footY,
          maxY: target.crownY,
          minZ: tz - 0.25,
          maxZ: tz + 0.25,
          height: headBandHeight,
        };
        const modHeadPts = sampleHeadPointsFromPositions(
          rawBody.map((m) => ({ positions: m.positions, upAxis })),
          modHeadBand,
        );
        flipX = shouldMirrorX(
          modHeadPts,
          source.rigAnchor.mirrorProbePoints.map(([x, y, z]) => [x, y, z]),
        );
      }
      const xSign = flipX ? -1 : 1;

      if (isNativeOneToOne) {
        // Exact 1:1 native HoYo coordinates when neck & head match the official skeleton rig.
        scale = 1;
      } else if (sameArchetype) {
        // Micro-snap only if heels or stature shifted the neck outside the native collar band.
        scale = 1;
        if (neckDiffY > 0.025) {
          offsetY = ty - srcAnchorY;
          const dx = tx - snx * xSign;
          offsetX = Math.abs(dx) >= 0.015 ? dx : 0;
          const dz = tz - snz;
          offsetZ = Math.abs(dz) >= 0.04 ? dz : 0;
        }
      } else {
        // Cross-archetype (e.g. Girl FBX on Tall Lady Arlecchino or Loli Klee):
        // gentle anime head scale anchored directly onto neck joint, immune to tall hats/ears.
        const srcTorsoH = Math.max(srcAnchorY - source.rigAnchor.footY, 0.45);
        const modTorsoH = Math.max(ty - target.footY, 0.45);
        const bodyRatio = modTorsoH / srcTorsoH;
        scale = Math.max(0.84, Math.min(1.14, 1 + (bodyRatio - 1) * 0.45));
        offsetX = tx - snx * scale * xSign;
        offsetY = ty - srcAnchorY * scale;
        offsetZ = tz - snz * scale;
      }

      // Guard scalp ceiling vs chin floor on coarse FBX placement (never pull down 1:1 native rigs).
      const coarseTopY = srcBounds.maxY * scale + offsetY;
      const coarseMinY = srcBounds.minY * scale + offsetY;
      if (!isNativeOneToOne && !target.isHeadless && coarseTopY > target.crownY + 0.008) {
        const maxDrop = Math.max(0, coarseMinY - (ty - 0.014));
        offsetY -= Math.min(0.06, maxDrop, coarseTopY - (target.crownY + 0.004));
      }
    } else {
      // Template face (ZZMI / EFMI / cross-mod): scale by anatomical neck/torso proportion.
      const srcCenterX = (srcBounds.minX + srcBounds.maxX) * 0.5;
      const refNeckH = isEfmiTemplate ? 1.417 : 1.24;
      const modNeckH = Math.max(ty - target.footY, 0.4);
      const bodyRatio = modNeckH / (target.isHeadless ? refNeckH + 0.03 : refNeckH);
      scale = Math.max(0.86, Math.min(1.08, 1 + (bodyRatio - 1) * 0.35));

      offsetX = tx - srcCenterX * scale;
      if (target.isHeadless) {
        // Headless body (`Nekomata`, `Ellen`, `Gilberta`): anchor chin/collar flush onto neck rim.
        const headlessSink = isEfmiTemplate ? 0.004 : 0.012;
        offsetY = ty - headlessSink - srcBounds.minY * scale;
        offsetZ = tz - 0.006 - srcBounds.minZ * scale;
      } else if (target.hasWideFloatingHairCap) {
        // Floating hair cap with missing torso neck pinch (`Ellen` swimsuit cap / `Corin`):
        offsetY = target.crownY - 0.025 - srcBounds.maxY * scale;
        const minSafeFrontZ = tz + 0.058;
        if (target.bangsFrontZ !== null && target.bangsFrontZ > tz + 0.02) {
          const desiredFrontZ = Math.max(
            minSafeFrontZ,
            Math.min(tz + 0.115, target.bangsFrontZ - 0.006),
          );
          offsetZ = desiredFrontZ - srcBounds.maxZ * scale;
        } else {
          offsetZ = Math.max(
            tz - 0.006 - srcBounds.minZ * scale,
            minSafeFrontZ - srcBounds.maxZ * scale,
          );
        }
      } else {
        // Haired mod with known neck anchor:
        // - ZZMI (`Anby`, `Nicole`, `Belle`): native chin `Face.minY` sits +2.4cm above `NeckBone.center`
        //   (aligns eyes directly behind `Anby`'s visor/glasses).
        // - EFMI (`Ardelia`, `Chen Qianyu`): `Perlica Component1` includes upper neck collar (+1.0cm).
        const neckOffsetY = isEfmiTemplate ? 0.01 : 0.024;
        offsetY = ty + neckOffsetY - srcBounds.minY * scale;
        const estTop = srcBounds.maxY * scale + offsetY;
        if (estTop > target.crownY - 0.008) {
          const minOffsetFloor = isEfmiTemplate ? -0.006 : 0.01;
          const maxDrop = Math.max(0, neckOffsetY - minOffsetFloor);
          offsetY -= Math.min(0.055, maxDrop, estTop - (target.crownY - 0.008));
        }
        const minSafeFrontZ = tz + 0.062;
        if (target.bangsFrontZ !== null && target.bangsFrontZ > tz + 0.04) {
          const desiredFrontZ = Math.max(
            minSafeFrontZ,
            Math.min(tz + 0.115, target.bangsFrontZ - 0.006),
          );
          offsetZ = desiredFrontZ - srcBounds.maxZ * scale;
        } else {
          offsetZ = Math.max(
            tz - 0.006 - srcBounds.minZ * scale,
            minSafeFrontZ - srcBounds.maxZ * scale,
          );
        }
      }
    }
  }

  // Build coarse-placed canonical Y-up positions for Stage 2 BVH check.
  const xSign = flipX ? -1 : 1;
  const coarseCanonicalBounds: Bounds3 = {
    minX: Math.min(srcBounds.minX * scale * xSign, srcBounds.maxX * scale * xSign) + offsetX,
    maxX: Math.max(srcBounds.minX * scale * xSign, srcBounds.maxX * scale * xSign) + offsetX,
    minY: srcBounds.minY * scale + offsetY,
    maxY: srcBounds.maxY * scale + offsetY,
    minZ: srcBounds.minZ * scale + offsetZ,
    maxZ: srcBounds.maxZ * scale + offsetZ,
    height: srcBounds.height * scale,
  };

  // Stage 2: Single Active-Only BVH Cavity Refinement (skipped on headless bodies).
  let extraScale = 1;
  let bvhDeltaX = 0;
  let bvhDeltaY = 0;
  let bvhDeltaZ = 0;
  let usedBvhRefinement = false;

  if (target && !target.isHeadless && rawBody.length > 0) {
    const [tx, ty, tz] = target.neckCenter;
    const probe = probeHairCavityWithBvh(
      rawBody,
      upAxis,
      ty,
      tx,
      tz,
      target.crownY,
      THREE,
      target.faceWidthW,
    );
    if (probe && probe.rayHits >= 2) {
      const refinedW = estimateFaceWidthW({
        cavityWidthX: probe.cavityWidthX,
        neckRingRadius: target.neckRadius,
        anatHeight: Math.min(target.crownY - target.footY, 1.95),
      });
      const ref = computeBvhFaceRefinement(coarseCanonicalBounds, ty, tz, probe, refinedW);
      extraScale = ref.extraScale;
      bvhDeltaX = ref.deltaX;
      // Preserve exact vertical eye/chin coordinates on native 1:1 HoYo skeleton FBX rigs
      // (`Barbara`, `Aloy`, `Zhongli`) while still allowing Z bangs tuck (`Zibai`).
      bvhDeltaY = isNativeOneToOne ? 0 : ref.deltaY;
      bvhDeltaZ = ref.deltaZ;
      // Enforce hard anatomical chin floor so BVH can NEVER sink chin below neck (`Barbara`)
      // or drag haired ZZMI eyes below visor/glasses (`Anby`).
      if (!isNativeOneToOne) {
        const midY = (coarseCanonicalBounds.minY + coarseCanonicalBounds.maxY) * 0.5;
        const finalMinY = midY + (coarseCanonicalBounds.minY - midY) * extraScale + bvhDeltaY;
        const minChinFloor =
          source.kind === 'template' && !isEfmiTemplate && target.crownY >= ty + 0.24
            ? ty + 0.012
            : ty - 0.014;
        if (finalMinY < minChinFloor) {
          bvhDeltaY += minChinFloor - finalMinY;
        }
      }
      usedBvhRefinement =
        Math.abs(extraScale - 1) >= 1e-4 ||
        Math.abs(bvhDeltaX) >= 1e-4 ||
        Math.abs(bvhDeltaY) >= 1e-4 ||
        Math.abs(bvhDeltaZ) >= 1e-4;
    }
  }

  const midX = (coarseCanonicalBounds.minX + coarseCanonicalBounds.maxX) * 0.5;
  const midY = (coarseCanonicalBounds.minY + coarseCanonicalBounds.maxY) * 0.5;
  const midZ = (coarseCanonicalBounds.minZ + coarseCanonicalBounds.maxZ) * 0.5;

  const placedMeshes: ParsedMeshInput[] = source.meshes.map((mesh) => {
    const src = mesh.positions;
    const outPos = new Float32Array(src.length);
    for (let i = 0; i < src.length; i += 3) {
      const cx0 = src[i]! * scale * xSign + offsetX;
      const cy0 = src[i + 1]! * scale + offsetY;
      const cz0 = src[i + 2]! * scale + offsetZ;
      const cx = midX + (cx0 - midX) * extraScale + bvhDeltaX;
      const cy = midY + (cy0 - midY) * extraScale + bvhDeltaY;
      const cz = midZ + (cz0 - midZ) * extraScale + bvhDeltaZ;
      const [wx, wy, wz] = fromCanonical(cx, cy, cz, upAxis);
      outPos[i] = wx;
      outPos[i + 1] = wy;
      outPos[i + 2] = wz;
    }

    let outNorms: Float32Array | null = null;
    if (mesh.normals) {
      outNorms = new Float32Array(mesh.normals.length);
      for (let i = 0; i < mesh.normals.length; i += 3) {
        const [nx, ny, nz] = fromCanonical(
          mesh.normals[i]! * xSign,
          mesh.normals[i + 1]!,
          mesh.normals[i + 2]!,
          upAxis,
        );
        outNorms[i] = nx;
        outNorms[i + 1] = ny;
        outNorms[i + 2] = nz;
      }
    }

    let outIndices: Uint16Array | Uint32Array = mesh.indices;
    if (flipX) {
      const cloned =
        mesh.indices instanceof Uint16Array
          ? new Uint16Array(mesh.indices)
          : new Uint32Array(mesh.indices);
      for (let t = 0; t + 2 < cloned.length; t += 3) {
        const tmp = cloned[t + 1]!;
        cloned[t + 1] = cloned[t + 2]!;
        cloned[t + 2] = tmp;
      }
      outIndices = cloned;
    }

    return {
      ...mesh,
      positions: outPos,
      normals: outNorms,
      indices: outIndices,
    };
  });

  const placedFaceBounds = computeCanonicalAabb(placedMeshes, upAxis) ?? coarseCanonicalBounds;
  return {
    meshes: placedMeshes,
    placedFaceBounds,
    appliedTransform: {
      scale: scale * extraScale,
      flipX,
      offset: [offsetX + bvhDeltaX, offsetY + bvhDeltaY, offsetZ + bvhDeltaZ],
      usedBvhRefinement,
    },
  };
}
