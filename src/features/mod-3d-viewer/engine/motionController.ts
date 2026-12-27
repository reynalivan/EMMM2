import type { BufferAttribute, BufferGeometry } from 'three';
import {
  buildGlobalArmSegmentation,
  type ArmSegmentationCache,
  type ArmSidePose,
} from './armSegmentation';
import {
  applyHairSpringToMeshPositions,
  buildHairSpringSimulation,
  computeHeadTurnYawRad,
  resetHairSpringSimulation,
  stepHairSpring,
  type HairSpringSimulation,
} from './hairSpringSolver';
import {
  estimateHeadFrame,
  estimateHeadFrameFromAnchor,
  type HeadAnchorLike,
  type HeadFrame,
} from './headFrame';
import {
  computeCanonicalAabb,
  estimateAnatomicalNeckAnchor,
  smoothstep,
  wendlandC2,
} from './meshMath';
import type { Mod3dAnimationMode } from './webGpuEngineTypes';

export interface MotionMeshEntry {
  id: string;
  geo: BufferGeometry;
  isFace: boolean;
  upAxis: 'y' | 'z';
  isHairHint?: boolean;
}

interface TrackedMeshState {
  id: string;
  geo: BufferGeometry;
  isFace: boolean;
  upAxis: 'y' | 'z';
  basePositions: Float32Array;
  chestMaskL: Float32Array;
  chestMaskR: Float32Array;
  torsoMask: Float32Array;
  hipSwayMask: Float32Array;
  headMask: Float32Array;
  armMaskL: Float32Array;
  armMaskR: Float32Array;
  armAlongL: Float32Array;
  armAlongR: Float32Array;
  activeVertexIndices: Uint32Array;
}

interface SpringState {
  y: number;
  vy: number;
  z: number;
  vz: number;
}

interface CharacterBounds {
  minX: number;
  maxX: number;
  minY: number;
  maxY: number;
  minZ: number;
  maxZ: number;
  centerX: number;
  centerZ: number;
  height: number;
  anatHeight: number;
  neckY: number;
  shoulderY: number;
  shoulderOffsetX: number;
  hipHalfWidth: number;
  bodyContour: Float32Array;
  leftArm: ArmSidePose;
  rightArm: ArmSidePose;
}

function resolvePivotNeckY(
  entries: readonly TrackedMeshState[],
  headAnchor: HeadAnchorLike | null,
  minX: number,
  maxX: number,
  minY: number,
  maxY: number,
  minZ: number,
  maxZ: number,
  height: number,
): number {
  if (headAnchor && Number.isFinite(headAnchor.neck_center[1])) {
    return headAnchor.neck_center[1];
  }
  const faceBounds = computeCanonicalAabb(
    entries.filter((m) => m.isFace).map((m) => ({ positions: m.basePositions, upAxis: m.upAxis })),
  );
  if (faceBounds && faceBounds.height > 0.04) {
    const chinNorm = (faceBounds.minY - minY) / height;
    if (chinNorm >= 0.55 && chinNorm <= 0.92) {
      const margin = Math.max(height * 0.02, faceBounds.height * 0.12);
      return Math.max(
        minY + height * 0.62,
        Math.min(minY + height * 0.86, faceBounds.minY - margin),
      );
    }
  }
  let totalVerts = 0;
  for (const m of entries) totalVerts += Math.floor(m.basePositions.length / 3);
  if (totalVerts >= 120) {
    const stride = Math.max(1, Math.floor(totalVerts / 4000));
    const sampled: Array<[number, number, number]> = [];
    for (const m of entries) {
      const pos = m.basePositions;
      const vCount = Math.floor(pos.length / 3);
      const isZUp = m.upAxis === 'z';
      for (let i = 0; i < vCount; i += stride) {
        const i3 = i * 3;
        sampled.push(
          isZUp ? [pos[i3]!, pos[i3 + 2]!, -pos[i3 + 1]!] : [pos[i3]!, pos[i3 + 1]!, pos[i3 + 2]!],
        );
      }
    }
    const anchor = estimateAnatomicalNeckAnchor(sampled, {
      minX,
      maxX,
      minY,
      maxY,
      minZ,
      maxZ,
      height,
    });
    if (anchor) {
      return Math.max(minY + height * 0.62, Math.min(minY + height * 0.88, anchor.neckY));
    }
  }
  return minY + height * 0.83;
}

function computeCanonicalBounds(
  entries: readonly TrackedMeshState[],
  headAnchor: HeadAnchorLike | null,
  armSegCacheRef: { current: ArmSegmentationCache | null },
): CharacterBounds {
  const aabb = computeCanonicalAabb(
    entries.map((m) => ({ positions: m.basePositions, upAxis: m.upAxis })),
  );
  if (!aabb) {
    const h = 1.6;
    const armSeg = buildGlobalArmSegmentation(
      [],
      {
        minY: 0,
        anatHeight: h,
        centerX: 0,
        centerZ: 0,
        neckY: h * 0.83,
      },
      armSegCacheRef,
    );
    return {
      minX: -0.5,
      maxX: 0.5,
      minY: 0,
      maxY: h,
      minZ: -0.2,
      maxZ: 0.2,
      centerX: 0,
      centerZ: 0,
      height: h,
      anatHeight: h,
      neckY: h * 0.83,
      shoulderY: armSeg.shoulderY,
      shoulderOffsetX: armSeg.shoulderOffsetX,
      hipHalfWidth: armSeg.hipHalfWidth,
      bodyContour: armSeg.bodyContour,
      leftArm: armSeg.leftArm,
      rightArm: armSeg.rightArm,
    };
  }
  const { minX, maxX, minY, maxY, minZ, maxZ } = aabb;
  const height = Math.max(aabb.height, 0.001);
  const centerX = (minX + maxX) * 0.5;
  const centerZ = (minZ + maxZ) * 0.5;
  const neckY = resolvePivotNeckY(entries, headAnchor, minX, maxX, minY, maxY, minZ, maxZ, height);
  const anatHeight = Math.min(height, Math.max(height * 0.72, (neckY - minY) / 0.83));
  const armSeg = buildGlobalArmSegmentation(
    entries,
    {
      minY,
      anatHeight,
      centerX,
      centerZ,
      neckY,
    },
    armSegCacheRef,
  );
  return {
    minX,
    maxX,
    minY,
    maxY,
    minZ,
    maxZ,
    centerX,
    centerZ,
    height,
    anatHeight,
    neckY,
    shoulderY: armSeg.shoulderY,
    shoulderOffsetX: armSeg.shoulderOffsetX,
    hipHalfWidth: armSeg.hipHalfWidth,
    bodyContour: armSeg.bodyContour,
    leftArm: armSeg.leftArm,
    rightArm: armSeg.rightArm,
  };
}

function estimateBustAnchor(
  mesh: TrackedMeshState,
  bounds: CharacterBounds,
): { chestY: number; chestCenterZ: number; anatHeight: number } {
  const { minY, height, centerX, centerZ } = bounds;
  // Estimate anatomical chest peak from centerline front-protrusion buckets so headless mods
  // and tall headgear/bunny-ear mods jiggle the actual bust rather than stomach or neck.
  const buckets = 28;
  const maxZ = new Float32Array(buckets).fill(-Infinity);
  const count = new Uint32Array(buckets);
  const vCount = Math.floor(mesh.basePositions.length / 3);
  const centerBandX = Math.max(height * 0.095, 0.08);
  const pos = mesh.basePositions;
  const isZUp = mesh.upAxis === 'z';
  for (let i = 0; i < vCount; i += 1) {
    const i3 = i * 3;
    const x = pos[i3]!;
    const y = isZUp ? pos[i3 + 2]! : pos[i3 + 1]!;
    const z = isZUp ? -pos[i3 + 1]! : pos[i3 + 2]!;
    if (Math.abs(x - centerX) > centerBandX) continue;
    const t = (y - minY) / height;
    if (t < 0.42 || t > 0.92) continue;
    const bi = Math.min(buckets - 1, Math.max(0, Math.floor(((t - 0.42) / 0.5) * buckets)));
    count[bi]! += 1;
    if (z > maxZ[bi]!) maxZ[bi] = z;
  }
  let bestBucket = -1;
  let bestZ = -Infinity;
  for (let b = 0; b < buckets; b += 1) {
    if (count[b]! >= 6 && maxZ[b]! > bestZ) {
      bestZ = maxZ[b]!;
      bestBucket = b;
    }
  }
  if (bestBucket >= 0 && Number.isFinite(bestZ)) {
    const peakT = 0.42 + ((bestBucket + 0.5) / buckets) * 0.5;
    const chestY = minY + height * peakT;
    const anatHeight = Math.max(height * 0.82, Math.min(height * 1.18, (chestY - minY) / 0.69));
    return {
      chestY,
      chestCenterZ: Math.max(centerZ + anatHeight * 0.045, bestZ - anatHeight * 0.025),
      anatHeight,
    };
  }
  return {
    chestY: minY + height * 0.675,
    chestCenterZ: centerZ + height * 0.055,
    anatHeight: height,
  };
}

function buildMasksForMesh(mesh: TrackedMeshState, bounds: CharacterBounds): void {
  const vCount = Math.floor(mesh.basePositions.length / 3);
  const { minY, height, anatHeight: boundsAnatH, centerX, centerZ } = bounds;
  const { chestY, chestCenterZ, anatHeight } = estimateBustAnchor(mesh, bounds);
  const chestCenterOffsetX = anatHeight * 0.044;
  const chestRadX = anatHeight * 0.064;
  const chestRadY = anatHeight * 0.078;
  const chestRadZ = anatHeight * 0.085;
  const armGuardX = anatHeight * 0.105;
  const neckSpan = height * 0.055;
  const neckLo = bounds.neckY - neckSpan * 0.25;
  const neckHi = bounds.neckY + neckSpan * 0.45;
  const pos = mesh.basePositions;
  const isZUp = mesh.upAxis === 'z';
  let activeCount = 0;

  for (let i = 0; i < vCount; i += 1) {
    const i3 = i * 3;
    const x = pos[i3]!;
    const y = isZUp ? pos[i3 + 2]! : pos[i3 + 1]!;
    const z = isZUp ? -pos[i3 + 1]! : pos[i3 + 2]!;
    const anatYNorm = (y - minY) / boundsAnatH;
    const absDx = Math.abs(x - centerX);

    const tm = smoothstep(0.46, 0.8, anatYNorm);
    const hipW = smoothstep(0.08, 0.46, anatYNorm) * (1 - smoothstep(0.56, 0.82, anatYNorm));
    // Use the exact same spatial headMask for both face meshes and head/hair shells so separate
    // GIMI FBX face overlays stay 100% locked to the head cavity during idle nod/yaw/roll.
    const hm = smoothstep(neckLo, neckHi, y);
    mesh.torsoMask[i] = tm;
    mesh.hipSwayMask[i] = hipW;
    mesh.headMask[i] = hm;

    let cL = 0;
    let cR = 0;
    if (!mesh.isFace) {
      const armGuard = 1 - smoothstep(armGuardX * 0.78, armGuardX, absDx);
      const backGuard = smoothstep(centerZ + height * 0.005, centerZ + height * 0.04, z);
      const guard = armGuard * backGuard;
      if (guard > 1e-4) {
        const dLx = (x - (centerX - chestCenterOffsetX)) / chestRadX;
        const dRx = (x - (centerX + chestCenterOffsetX)) / chestRadX;
        const dy = (y - chestY) / chestRadY;
        const dz = (z - chestCenterZ) / chestRadZ;
        cL = wendlandC2(Math.sqrt(dLx * dLx + dy * dy + dz * dz)) * guard;
        cR = wendlandC2(Math.sqrt(dRx * dRx + dy * dy + dz * dz)) * guard;
      }
      mesh.chestMaskL[i] = cL;
      mesh.chestMaskR[i] = cR;
    }

    if (
      tm > 1e-4 ||
      hipW > 1e-4 ||
      hm > 1e-4 ||
      mesh.armMaskL[i]! > 1e-4 ||
      mesh.armMaskR[i]! > 1e-4 ||
      cL > 1e-4 ||
      cR > 1e-4
    ) {
      activeCount += 1;
    }
  }

  const activeIndices = new Uint32Array(activeCount);
  let writeIdx = 0;
  for (let i = 0; i < vCount; i += 1) {
    if (
      mesh.torsoMask[i]! > 1e-4 ||
      mesh.hipSwayMask[i]! > 1e-4 ||
      mesh.headMask[i]! > 1e-4 ||
      mesh.armMaskL[i]! > 1e-4 ||
      mesh.armMaskR[i]! > 1e-4 ||
      mesh.chestMaskL[i]! > 1e-4 ||
      mesh.chestMaskR[i]! > 1e-4
    ) {
      activeIndices[writeIdx] = i;
      writeIdx += 1;
    }
  }
  mesh.activeVertexIndices = activeIndices;
}

export interface MotionController {
  attachMeshes: (entries: readonly MotionMeshEntry[]) => void;
  updateBasePositions: (index: number, nextPositions: Float32Array) => void;
  updateBasePositionsBatch: (
    updates: ReadonlyArray<{ index: number; positions: Float32Array }>,
  ) => void;
  getBounds: () => CharacterBounds | null;
  getHeadFrame: () => HeadFrame | null;
  setHeadAnchor: (anchor: HeadAnchorLike | null) => void;
  setHairPhysicsAllowed: (allowed: boolean) => void;
  setAnimationMode: (mode: Mod3dAnimationMode) => void;
  getAnimationMode: () => Mod3dAnimationMode;
  setJiggleIntensity: (intensity: number) => void;
  triggerImpulse: (strength?: number) => void;
  feedOrbitDelta: (dx: number, dtSec: number) => void;
  isActive: () => boolean;
  step: (dtSec: number, hiddenDrawIds?: ReadonlySet<string>) => boolean;
  resetToNeutralPose: () => void;
  dispose: () => void;
}

export function createMotionController(): MotionController {
  let tracked: TrackedMeshState[] = [];
  let bounds: CharacterBounds | null = null;
  let headFrame: HeadFrame | null = null;
  let hairSim: HairSpringSimulation | null = null;
  let hairSimDirty = false;
  let headAnchor: HeadAnchorLike | null = null;
  let hairPhysicsAllowed = true;
  let hairOrbitYaw = 0;
  let hairOrbitVel = 0;
  let headTurnSec = 0;
  let masksDirty = false;
  const armSegCacheRef: { current: ArmSegmentationCache | null } = { current: null };
  let mode: Mod3dAnimationMode = 'pose';
  let jiggleIntensity = 0;
  let elapsedSec = 0;
  let idleAgeSec = 0;
  let prevVerticalAccelY = 0;
  let wasDeformed = false;
  const HAIR_HINT_RE = /hair|bangs|ponytail|twin|tail|braid|ribbon|ahoge|lock/i;

  const springL: SpringState = { y: 0, vy: 0, z: 0, vz: 0 };
  const springR: SpringState = { y: 0, vy: 0, z: 0, vz: 0 };

  const isSpringMoving = (s: SpringState) =>
    Math.abs(s.y) + Math.abs(s.vy) + Math.abs(s.z) + Math.abs(s.vz) > 1e-4;

  const clampDisp = (v: number, maxAmp: number) => Math.max(-maxAmp, Math.min(maxAmp, v));

  const integrateSpring = (
    s: SpringState,
    dt: number,
    stiffness: number,
    damping: number,
    extAy: number,
    extAz: number,
    maxAmp: number,
  ) => {
    const ay = -stiffness * s.y - damping * s.vy + extAy;
    const az = -stiffness * 0.85 * s.z - damping * 0.92 * s.vz + extAz;
    s.vy += ay * dt;
    s.vz += az * dt;
    s.y = clampDisp(s.y + s.vy * dt, maxAmp);
    s.z = clampDisp(s.z + s.vz * dt, maxAmp);
  };

  const restoreAllBasePositions = () => {
    for (const m of tracked) {
      const posAttr = m.geo.getAttribute('position') as BufferAttribute | undefined;
      if (!posAttr) continue;
      (posAttr.array as Float32Array).set(m.basePositions);
      posAttr.needsUpdate = true;
    }
  };

  const ensureMasksReady = () => {
    if (!masksDirty) return;
    masksDirty = false;
    if (tracked.length === 0) {
      bounds = null;
      headFrame = null;
      hairSim = null;
      hairSimDirty = false;
      return;
    }
    bounds = computeCanonicalBounds(tracked, headAnchor, armSegCacheRef);
    const faceBounds = computeCanonicalAabb(
      tracked
        .filter((m) => m.isFace)
        .map((m) => ({ positions: m.basePositions, upAxis: m.upAxis })),
    );
    headFrame = headAnchor
      ? estimateHeadFrameFromAnchor(headAnchor, faceBounds)
      : estimateHeadFrame({
          anatHeight: bounds.anatHeight,
          neckY: bounds.neckY,
          centerX: bounds.centerX,
          centerZ: bounds.centerZ,
          crownY: faceBounds ? faceBounds.maxY + 0.01 : bounds.maxY,
        });
    hairSimDirty = true;
    for (const m of tracked) {
      buildMasksForMesh(m, bounds);
    }
    if (wasDeformed) {
      restoreAllBasePositions();
    }
  };

  const ensureHairSimReady = () => {
    if (!hairPhysicsAllowed || !bounds || !headFrame) {
      hairSim = null;
      hairSimDirty = false;
      return;
    }
    if (!hairSimDirty && hairSim) return;
    hairSimDirty = false;
    const built = buildHairSpringSimulation(
      tracked.map((m) => ({
        id: m.id,
        positions: m.basePositions,
        isFace: m.isFace,
        upAxis: m.upAxis,
        isHairHint: HAIR_HINT_RE.test(m.id),
      })),
      headFrame,
      bounds.neckY,
      {
        minX: bounds.minX,
        maxX: bounds.maxX,
        minY: bounds.minY,
        maxY: bounds.maxY,
        minZ: bounds.minZ,
        maxZ: bounds.maxZ,
        height: bounds.height,
      },
    );
    hairSim = built.chains.length > 0 ? built : null;
  };

  return {
    attachMeshes(entries) {
      armSegCacheRef.current = null;
      bounds = null;
      headFrame = null;
      hairSim = null;
      hairSimDirty = false;
      tracked = entries.map((e) => {
        const posAttr = e.geo.getAttribute('position') as BufferAttribute | undefined;
        const base = posAttr ? new Float32Array(posAttr.array as Float32Array) : new Float32Array();
        const vCount = Math.floor(base.length / 3);
        return {
          id: e.id,
          geo: e.geo,
          isFace: e.isFace,
          upAxis: e.upAxis,
          basePositions: base,
          chestMaskL: new Float32Array(vCount),
          chestMaskR: new Float32Array(vCount),
          torsoMask: new Float32Array(vCount),
          hipSwayMask: new Float32Array(vCount),
          headMask: new Float32Array(vCount),
          armMaskL: new Float32Array(vCount),
          armMaskR: new Float32Array(vCount),
          armAlongL: new Float32Array(vCount),
          armAlongR: new Float32Array(vCount),
          activeVertexIndices: new Uint32Array(0),
        };
      });
      masksDirty = tracked.length > 0;
      idleAgeSec = 0;
      headTurnSec = 0;
      hairOrbitYaw = 0;
      hairOrbitVel = 0;
      wasDeformed = false;
      if (masksDirty && (mode !== 'pose' || jiggleIntensity > 0)) {
        ensureMasksReady();
      }
    },
    updateBasePositions(index, nextPositions) {
      const m = tracked[index];
      if (!m || m.basePositions.length !== nextPositions.length) return;
      m.basePositions.set(nextPositions);
      masksDirty = true;
      hairSimDirty = true;
    },
    updateBasePositionsBatch(updates) {
      let changed = false;
      for (const { index, positions } of updates) {
        const m = tracked[index];
        if (!m || m.basePositions.length !== positions.length) continue;
        m.basePositions.set(positions);
        changed = true;
      }
      if (!changed) return;
      masksDirty = true;
      hairSimDirty = true;
    },
    getBounds() {
      if (masksDirty) {
        ensureMasksReady();
      }
      return bounds;
    },
    getHeadFrame() {
      if (masksDirty) {
        ensureMasksReady();
      }
      return headFrame;
    },
    setHeadAnchor(anchor) {
      if (headAnchor === anchor) return;
      headAnchor = anchor;
      masksDirty = tracked.length > 0;
      hairSimDirty = true;
    },
    setHairPhysicsAllowed(allowed) {
      if (hairPhysicsAllowed === allowed) return;
      hairPhysicsAllowed = allowed;
      hairSimDirty = true;
      if (!allowed && hairSim) {
        resetHairSpringSimulation(hairSim);
        hairSim = null;
      }
    },
    setAnimationMode(nextMode) {
      if (nextMode !== mode) {
        idleAgeSec = 0;
        headTurnSec = 0;
        if (hairSim) {
          resetHairSpringSimulation(hairSim);
        }
      }
      mode = nextMode;
      if (mode !== 'pose' && masksDirty) {
        ensureMasksReady();
      }
      if (mode === 'pose' && !isSpringMoving(springL) && !isSpringMoving(springR)) {
        hairOrbitYaw = 0;
        hairOrbitVel = 0;
        if (wasDeformed) {
          restoreAllBasePositions();
          wasDeformed = false;
        }
      }
    },
    getAnimationMode: () => mode,
    setJiggleIntensity(intensity) {
      const next = Math.max(0, Math.min(100, intensity));
      if (next > jiggleIntensity + 1) {
        const pulse = Math.min(1, (next - jiggleIntensity) / 35);
        springL.vy += pulse * 0.25;
        springR.vy += pulse * 0.22;
        springL.vz += pulse * 0.18;
        springR.vz += pulse * 0.18;
      }
      jiggleIntensity = next;
      if (jiggleIntensity > 0 && masksDirty) {
        ensureMasksReady();
      }
    },
    triggerImpulse(strength = 1.0) {
      const norm = Math.max(0.2, jiggleIntensity / 100);
      const s = Math.max(0.1, Math.min(2, strength)) * norm;
      springL.vy -= 0.72 * s;
      springR.vy -= 0.65 * s;
      springL.vz += 0.54 * s;
      springR.vz += 0.5 * s;
    },
    feedOrbitDelta(dx, dtSec) {
      if (dtSec <= 0) return;
      const rawVel = Math.max(-80, Math.min(80, dx / Math.max(dtSec, 0.016)));
      if (hairPhysicsAllowed) {
        hairOrbitVel = Math.max(-3.5, Math.min(3.5, hairOrbitVel + rawVel * 0.012));
      }
      if (jiggleIntensity <= 0) return;
      const vel = rawVel * 0.004;
      const scale = jiggleIntensity / 100;
      springL.vz += Math.abs(vel) * scale * 0.3;
      springR.vz += Math.abs(vel) * scale * 0.3;
      springL.vy += vel * scale * 0.12;
      springR.vy -= vel * scale * 0.12;
    },
    isActive() {
      if (tracked.length === 0) return false;
      if (mode !== 'pose') return true;
      const hairMoving =
        hairPhysicsAllowed && (Math.abs(hairOrbitYaw) > 1e-4 || Math.abs(hairOrbitVel) > 1e-3);
      return isSpringMoving(springL) || isSpringMoving(springR) || hairMoving || wasDeformed;
    },
    step(rawDt, hiddenDrawIds) {
      if (tracked.length === 0) return false;
      const springActiveBefore = isSpringMoving(springL) || isSpringMoving(springR);
      const hairActiveBefore =
        hairPhysicsAllowed && (Math.abs(hairOrbitYaw) > 1e-4 || Math.abs(hairOrbitVel) > 1e-3);
      if (mode === 'pose' && jiggleIntensity <= 0 && !springActiveBefore && !hairActiveBefore) {
        if (wasDeformed) {
          restoreAllBasePositions();
          wasDeformed = false;
          return true;
        }
        return false;
      }
      if (masksDirty) {
        ensureMasksReady();
      }
      if (!bounds) return false;
      const dt = Math.min(0.05, Math.max(0.001, rawDt));
      const intensityNorm = jiggleIntensity / 100;

      // Update animation phase & spring external excitation.
      let bobY = 0;
      let breath = 0;
      let swayX = 0;
      let idleBlend = 0;
      if (mode === 'idle') {
        elapsedSec += dt;
        idleAgeSec += dt;
        headTurnSec = 0;
        idleBlend = smoothstep(0, 0.42, idleAgeSec);
        breath =
          (Math.sin(elapsedSec * 1.55) * 0.8 + Math.sin(elapsedSec * 0.72 + 0.4) * 0.2) * idleBlend;
        swayX = Math.sin(elapsedSec * 0.68) * bounds.anatHeight * 0.0052 * idleBlend;
        bobY = breath * bounds.anatHeight * 0.0016;
      } else if (mode === 'head_turn') {
        headTurnSec += dt;
        idleAgeSec = 0;
        if (headTurnSec >= 3.2) {
          headTurnSec = 0;
        }
      } else {
        idleAgeSec = 0;
        headTurnSec = 0;
      }

      if (hairPhysicsAllowed) {
        hairOrbitVel *= Math.exp(-9 * dt);
        hairOrbitYaw = Math.max(
          -0.35,
          Math.min(0.35, (hairOrbitYaw + hairOrbitVel * dt) * Math.exp(-7 * dt)),
        );
        if (Math.abs(hairOrbitYaw) <= 1e-4 && Math.abs(hairOrbitVel) <= 1e-3) {
          hairOrbitYaw = 0;
          hairOrbitVel = 0;
        }
      } else {
        hairOrbitYaw = 0;
        hairOrbitVel = 0;
      }

      const extAy = ((bobY - prevVerticalAccelY) / dt) * 1.8 * intensityNorm;
      prevVerticalAccelY = bobY;
      const maxAmp = bounds.height * 0.045;
      const stiffness = 140 - intensityNorm * 55;
      const damping = 9.5 - intensityNorm * 3.8;
      if (intensityNorm > 0 || isSpringMoving(springL) || isSpringMoving(springR)) {
        integrateSpring(springL, dt, stiffness, damping, extAy, Math.abs(extAy) * 0.45, maxAmp);
        integrateSpring(
          springR,
          dt,
          stiffness * 0.96,
          damping * 0.95,
          extAy * 0.94,
          Math.abs(extAy) * 0.42,
          maxAmp,
        );
        if (!isSpringMoving(springL)) {
          springL.y = 0;
          springL.vy = 0;
          springL.z = 0;
          springL.vz = 0;
        }
        if (!isSpringMoving(springR)) {
          springR.y = 0;
          springR.vy = 0;
          springR.z = 0;
          springR.vz = 0;
        }
      }

      const springActive = isSpringMoving(springL) || isSpringMoving(springR);
      const hairActive =
        hairPhysicsAllowed && (Math.abs(hairOrbitYaw) > 1e-4 || Math.abs(hairOrbitVel) > 1e-3);
      if (mode === 'pose' && !springActive && !hairActive) {
        if (wasDeformed) {
          restoreAllBasePositions();
          wasDeformed = false;
          return true;
        }
        return false;
      }

      const scaleAmp = intensityNorm * bounds.height * 0.026;
      const jLy = springL.y * (0.4 + scaleAmp * 18);
      const jLz = springL.z * (0.4 + scaleAmp * 18);
      const jRy = springR.y * (0.4 + scaleAmp * 18);
      const jRz = springR.z * (0.4 + scaleAmp * 18);

      const neckY = bounds.neckY;
      const centerX = bounds.centerX;
      const centerZ = bounds.centerZ;
      const ah = bounds.anatHeight;
      const breathLiftY = breath * ah * 0.0022;
      const breathPushZ = breath * ah * 0.0034;

      // Precompute left & right shoulder/elbow/wrist/knuckle/PIP pivots & full-weight trig once per frame.
      const computeArmFrame = (arm: ArmSidePose, sideSign: -1 | 1, phaseOffset: number) => {
        const pivX = arm.shoulderX + swayX * 0.85;
        const pivY = arm.shoulderY + breathLiftY;
        const pivZ = arm.shoulderZ;
        const swayLag = Math.sin(elapsedSec * 0.68 - 0.55 + phaseOffset) * 0.015 * idleBlend;
        const breathFlare = -breath * 0.014;
        const dropAngle = Math.max(0, arm.shoulderDropAngle * idleBlend + breathFlare + swayLag);
        const shoulderZ = -sideSign * dropAngle;
        const shoulderPitch =
          -(0.02 + Math.sin(elapsedSec * 0.82 + phaseOffset) * 0.014) * idleBlend;
        const shZCos = Math.cos(shoulderZ);
        const shZSin = Math.sin(shoulderZ);
        const shPCos = Math.cos(shoulderPitch);
        const shPSin = Math.sin(shoulderPitch);

        const elbowBend = -(0.075 + Math.sin(elapsedSec * 1.15 + phaseOffset) * 0.018) * idleBlend;
        const wristTuck = -sideSign * arm.elbowInwardAngle * idleBlend;
        const wristRelaxZ = -sideSign * 0.075 * idleBlend;
        const breathCurl = -breath * 0.04;
        const elBCos = Math.cos(elbowBend);
        const elBSin = Math.sin(elbowBend);
        const wrTCos = Math.cos(wristTuck);
        const wrTSin = Math.sin(wristTuck);
        const wrRCos = Math.cos(wristRelaxZ);
        const wrRSin = Math.sin(wristRelaxZ);

        const evalShoulder = (frac: number) => {
          const rx0 = arm.dirX * arm.armLength * frac;
          const ry0 = arm.dirY * arm.armLength * frac;
          const rz0 = arm.dirZ * arm.armLength * frac;
          const x1 = pivX + rx0 * shZCos - ry0 * shZSin;
          const ry1 = rx0 * shZSin + ry0 * shZCos;
          return {
            x: x1,
            y: pivY + ry1 * shPCos - rz0 * shPSin,
            z: pivZ + ry1 * shPSin + rz0 * shPCos,
          };
        };

        const elbow = evalShoulder(0.48);
        const ex = elbow.x;
        const ey = elbow.y;
        const ez = elbow.z;

        const evalArm = (frac: number) => {
          const p = evalShoulder(frac);
          let ax = p.x;
          let ay = p.y;
          let az = p.z;
          const ew = smoothstep(0.5, 0.76, frac);
          if (ew > 1e-4) {
            const cE = ew >= 0.9999 ? elBCos : Math.cos(elbowBend * ew);
            const sE = ew >= 0.9999 ? elBSin : Math.sin(elbowBend * ew);
            const dyE = ay - ey;
            const dzE = az - ez;
            ay = ey + dyE * cE - dzE * sE;
            az = ez + dyE * sE + dzE * cE;

            const cT = ew >= 0.9999 ? wrTCos : Math.cos(wristTuck * ew);
            const sT = ew >= 0.9999 ? wrTSin : Math.sin(wristTuck * ew);
            const dxT = ax - ex;
            const dyT = ay - ey;
            ax = ex + dxT * cT - dyT * sT;
            ay = ey + dxT * sT + dyT * cT;
          }
          return { x: ax, y: ay, z: az };
        };

        const wrist = evalArm(0.78);
        const wx = wrist.x;
        const wy = wrist.y;
        const wz = wrist.z;

        const evalHandPivot = (frac: number) => {
          const h = evalArm(frac);
          let hx = h.x;
          let hy = h.y;
          const ww = smoothstep(0.75, 0.85, frac);
          if (ww > 1e-4) {
            const cW = ww >= 0.9999 ? wrRCos : Math.cos(wristRelaxZ * ww);
            const sW = ww >= 0.9999 ? wrRSin : Math.sin(wristRelaxZ * ww);
            const dxW = hx - wx;
            const dyW = hy - wy;
            hx = wx + dxW * cW - dyW * sW;
            hy = wy + dxW * sW + dyW * cW;
          }
          return { x: hx, y: hy, z: h.z };
        };

        const knuckle = evalHandPivot(0.87);
        const pip = evalHandPivot(0.935);

        return {
          arm,
          sideSign,
          pivX,
          pivY,
          pivZ,
          shoulderZ,
          shoulderPitch,
          shZCos,
          shZSin,
          shPCos,
          shPSin,
          ex,
          ey,
          ez,
          elbowBend,
          wristTuck,
          elBCos,
          elBSin,
          wrTCos,
          wrTSin,
          wx,
          wy,
          wz,
          wristRelaxZ,
          wrRCos,
          wrRSin,
          kx: knuckle.x,
          ky: knuckle.y,
          kz: knuckle.z,
          px2: pip.x,
          py2: pip.y,
          breathCurl,
        };
      };

      const leftArmFrame = mode === 'idle' ? computeArmFrame(bounds.leftArm, -1, 0) : null;
      const rightArmFrame = mode === 'idle' ? computeArmFrame(bounds.rightArm, 1, 0.85) : null;
      const isIdle = mode === 'idle';
      const isHeadTurn = mode === 'head_turn';
      const headNodBase = isIdle ? Math.sin(elapsedSec * 1.05) * 0.026 * idleBlend : 0;
      const headYawBase = isHeadTurn
        ? computeHeadTurnYawRad(headTurnSec)
        : isIdle
          ? Math.sin(elapsedSec * 0.52) * 0.038 * idleBlend
          : 0;
      const headRollBase = isIdle ? Math.sin(elapsedSec * 0.41 + 0.8) * 0.02 * idleBlend : 0;
      const headNodCos = Math.cos(headNodBase);
      const headNodSin = Math.sin(headNodBase);
      const headYawCos = Math.cos(headYawBase);
      const headYawSin = Math.sin(headYawBase);
      const headRollCos = Math.cos(headRollBase);
      const headRollSin = Math.sin(headRollBase);

      ensureHairSimReady();
      if (hairSim) {
        stepHairSpring(
          hairSim,
          dt,
          headYawBase + hairOrbitYaw,
          headNodBase,
          swayX * 0.85,
          breathLiftY,
          0.4,
          42,
          0.0,
        );
      }

      for (let meshIdx = 0; meshIdx < tracked.length; meshIdx += 1) {
        const m = tracked[meshIdx]!;
        if (hiddenDrawIds?.has(m.id)) continue;
        const posAttr = m.geo.getAttribute('position') as BufferAttribute | undefined;
        if (!posAttr) continue;
        const active = m.activeVertexIndices;
        if (active.length === 0) continue;
        const arr = posAttr.array as Float32Array;
        const base = m.basePositions;
        const isZUp = m.upAxis === 'z';
        const torsoMask = m.torsoMask;
        const hipSwayMask = m.hipSwayMask;
        const headMask = m.headMask;
        const armMaskL = m.armMaskL;
        const armMaskR = m.armMaskR;
        const armAlongL = m.armAlongL;
        const armAlongR = m.armAlongR;
        const chestMaskL = m.chestMaskL;
        const chestMaskR = m.chestMaskR;

        for (let ai = 0; ai < active.length; ai += 1) {
          const i = active[ai]!;
          const i3 = i * 3;
          const ox = base[i3]!;
          const oy = base[i3 + 1]!;
          const oz = base[i3 + 2]!;
          let px = ox;
          let py = isZUp ? oz : oy;
          let pz = isZUp ? -oy : oz;
          const bz = pz;
          const hm = headMask[i]!;

          if (isIdle) {
            const tm = torsoMask[i]!;
            const hipW = hipSwayMask[i]!;
            const amL = armMaskL[i]!;
            const amR = armMaskR[i]!;

            // Subtle contrapposto hip shift + organic torso breathing (feet stay planted).
            px += swayX * (0.85 * tm + 1.25 * hipW);
            py += breathLiftY * tm;
            pz += breathPushZ * tm * (bz > centerZ ? 1 : 0.15);

            // Articulated arm auto-fit (shoulder -> elbow -> wrist -> cascaded fingers + hip cushion).
            const armW = amL + amR;
            if (armW > 1e-4) {
              const isLeft = amL >= amR;
              const af = isLeft ? leftArmFrame! : rightArmFrame!;
              const alongFrac = isLeft ? armAlongL[i]! : armAlongR[i]!;
              const fullArm = armW >= 0.9999;

              const cSZ = fullArm ? af.shZCos : Math.cos(af.shoulderZ * armW);
              const sSZ = fullArm ? af.shZSin : Math.sin(af.shoulderZ * armW);
              const rSx = px - af.pivX;
              const rSy = py - af.pivY;
              px = af.pivX + rSx * cSZ - rSy * sSZ;
              py = af.pivY + rSx * sSZ + rSy * cSZ;

              const cSP = fullArm ? af.shPCos : Math.cos(af.shoulderPitch * armW);
              const sSP = fullArm ? af.shPSin : Math.sin(af.shoulderPitch * armW);
              const rPy = py - af.pivY;
              const rPz = pz - af.pivZ;
              py = af.pivY + rPy * cSP - rPz * sSP;
              pz = af.pivZ + rPy * sSP + rPz * cSP;

              const elbowW = smoothstep(0.5, 0.76, alongFrac) * armW;
              if (elbowW > 1e-4) {
                const fullEl = elbowW >= 0.9999;
                const cEB = fullEl ? af.elBCos : Math.cos(af.elbowBend * elbowW);
                const sEB = fullEl ? af.elBSin : Math.sin(af.elbowBend * elbowW);
                const rEy = py - af.ey;
                const rEz = pz - af.ez;
                py = af.ey + rEy * cEB - rEz * sEB;
                pz = af.ez + rEy * sEB + rEz * cEB;

                const cWT = fullEl ? af.wrTCos : Math.cos(af.wristTuck * elbowW);
                const sWT = fullEl ? af.wrTSin : Math.sin(af.wristTuck * elbowW);
                const rTx = px - af.ex;
                const rTy = py - af.ey;
                px = af.ex + rTx * cWT - rTy * sWT;
                py = af.ey + rTx * sWT + rTy * cWT;
              }

              // Soft wrist relaxation & natural cascaded finger curl (Index < Middle < Ring < Pinky).
              if (alongFrac > 0.74) {
                const wristW = smoothstep(0.75, 0.85, alongFrac) * armW;
                if (wristW > 1e-4) {
                  const fullWr = wristW >= 0.9999;
                  const cWR = fullWr ? af.wrRCos : Math.cos(af.wristRelaxZ * wristW);
                  const sWR = fullWr ? af.wrRSin : Math.sin(af.wristRelaxZ * wristW);
                  const rWx = px - af.wx;
                  const rWy = py - af.wy;
                  px = af.wx + rWx * cWR - rWy * sWR;
                  py = af.wy + rWx * sWR + rWy * cWR;
                }

                if (alongFrac > 0.84) {
                  // Front (+Z) = thumb/index, back (-Z) = ring/pinky across GIMI, SRMI, ZZMI, EFMI.
                  const fingerZNorm = Math.max(
                    -1,
                    Math.min(1, (bz - af.arm.handCenterZ) / af.arm.handZHalfSpan),
                  );
                  const isThumb = fingerZNorm > 0.62 && alongFrac < 0.945;
                  // Gently close stiff A-pose starfish finger spread along Z while keeping palm solid.
                  const splayW = smoothstep(0.85, 0.99, alongFrac) * armW * idleBlend;
                  if (splayW > 1e-4) {
                    const closeStrength = isThumb ? 0.1 : 0.09;
                    pz += (af.kz - pz) * closeStrength * splayW;
                  }

                  const mcpW = smoothstep(0.845, 0.945, alongFrac) * armW * idleBlend;
                  if (mcpW > 1e-4) {
                    if (isThumb) {
                      // Thumb relaxes softly inward toward palm without over-curling.
                      const thumbCurl = -af.sideSign * (0.2 + af.breathCurl * 0.4) * mcpW;
                      const cT = Math.cos(thumbCurl);
                      const sT = Math.sin(thumbCurl);
                      const rKx = px - af.kx;
                      const rKy = py - af.ky;
                      px = af.kx + rKx * cT - rKy * sT;
                      py = af.ky + rKx * sT + rKy * cT;
                    } else {
                      const cascadeT = Math.max(0, Math.min(1, (0.62 - fingerZNorm) / 1.52));
                      const mcpCurl =
                        -af.sideSign * (0.25 + cascadeT * 0.24 + af.breathCurl) * mcpW;
                      const cM = Math.cos(mcpCurl);
                      const sM = Math.sin(mcpCurl);
                      const rKx = px - af.kx;
                      const rKy = py - af.ky;
                      px = af.kx + rKx * cM - rKy * sM;
                      py = af.ky + rKx * sM + rKy * cM;

                      const pipW = smoothstep(0.915, 1.0, alongFrac) * armW * idleBlend;
                      if (pipW > 1e-4) {
                        const pipCurl =
                          -af.sideSign * (0.21 + cascadeT * 0.24 + af.breathCurl * 0.5) * pipW;
                        const cP = Math.cos(pipCurl);
                        const sP = Math.sin(pipCurl);
                        const rPx2 = px - af.px2;
                        const rPy2 = py - af.py2;
                        px = af.px2 + rPx2 * cP - rPy2 * sP;
                        py = af.py2 + rPx2 * sP + rPy2 * cP;
                      }
                    }
                  }
                }
              }
            }

            // Gentle head micro-nod, yaw & subtle natural roll tilt.
            if (hm > 1e-4) {
              const fullH = hm >= 0.9999;
              const cN = fullH ? headNodCos : Math.cos(headNodBase * hm);
              const sN = fullH ? headNodSin : Math.sin(headNodBase * hm);
              const rNy = py - neckY;
              const rNz = pz - centerZ;
              py = neckY + rNy * cN - rNz * sN;
              pz = centerZ + rNy * sN + rNz * cN;

              const cY = fullH ? headYawCos : Math.cos(headYawBase * hm);
              const sY = fullH ? headYawSin : Math.sin(headYawBase * hm);
              const rYx = px - centerX;
              const rYz = pz - centerZ;
              px = centerX + rYx * cY + rYz * sY;
              pz = centerZ - rYx * sY + rYz * cY;

              const cR = fullH ? headRollCos : Math.cos(headRollBase * hm);
              const sR = fullH ? headRollSin : Math.sin(headRollBase * hm);
              const rRx = px - centerX;
              const rRy = py - neckY;
              px = centerX + rRx * cR - rRy * sR;
              py = neckY + rRx * sR + rRy * cR;
            }
          } else if (isHeadTurn && hm > 1e-4) {
            const fullH = hm >= 0.9999;
            const cY = fullH ? headYawCos : Math.cos(headYawBase * hm);
            const sY = fullH ? headYawSin : Math.sin(headYawBase * hm);
            const rYx = px - centerX;
            const rYz = pz - centerZ;
            px = centerX + rYx * cY + rYz * sY;
            pz = centerZ - rYx * sY + rYz * cY;
          }

          const cL = chestMaskL[i]!;
          const cR = chestMaskR[i]!;
          if (cL > 1e-4 || cR > 1e-4) {
            py += cL * jLy + cR * jRy;
            pz += cL * jLz + cR * jRz;
          }

          if (isZUp) {
            arr[i3] = px;
            arr[i3 + 1] = -pz;
            arr[i3 + 2] = py;
          } else {
            arr[i3] = px;
            arr[i3 + 1] = py;
            arr[i3 + 2] = pz;
          }
        }
        if (hairSim && !m.isFace) {
          applyHairSpringToMeshPositions(
            hairSim,
            meshIdx,
            base,
            arr,
            m.upAxis,
            isHeadTurn ? 1 : isIdle ? idleBlend : 1,
            true,
          );
        }
        posAttr.needsUpdate = true;
      }

      wasDeformed = true;
      return true;
    },
    resetToNeutralPose() {
      springL.y = 0;
      springL.vy = 0;
      springL.z = 0;
      springL.vz = 0;
      springR.y = 0;
      springR.vy = 0;
      springR.z = 0;
      springR.vz = 0;
      idleAgeSec = 0;
      headTurnSec = 0;
      hairOrbitYaw = 0;
      hairOrbitVel = 0;
      prevVerticalAccelY = 0;
      if (hairSim) {
        resetHairSpringSimulation(hairSim);
      }
      if (wasDeformed) {
        restoreAllBasePositions();
        wasDeformed = false;
      }
    },
    dispose() {
      armSegCacheRef.current = null;
      tracked = [];
      bounds = null;
      headFrame = null;
      hairSim = null;
      hairSimDirty = false;
      masksDirty = false;
    },
  };
}
