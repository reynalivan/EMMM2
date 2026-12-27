import { estimateHeadFrame, isInsideSkullEllipsoid, type HeadFrame } from './headFrame';
import { fromCanonical, smoothstep, toCanonical, type Bounds3 } from './meshMath';

export interface HairSpringInputMesh {
  id: string;
  positions: Float32Array;
  isFace: boolean;
  upAxis: 'y' | 'z';
  isHairHint?: boolean;
}

export interface HairSpringChain {
  id: string;
  sectorIndex: number;
  jointCount: number;
  restPositions: Float32Array;
  currentHeadPositions: Float32Array;
  currPositions: Float32Array;
  prevPositions: Float32Array;
  restLengths: Float32Array;
  rigidLeadingCount: number;
  segmentQuats: Float32Array;
  jointRadius: number;
}

export interface HairChainBinding {
  meshIndex: number;
  vertexIndices: Uint32Array;
  chainIndices: Uint16Array;
  segA: Uint8Array;
  segB: Uint8Array;
  alphaA: Float32Array;
  alphaB: Float32Array;
  rootWeight: Float32Array;
}

export interface HairSpringSimulation {
  chains: HairSpringChain[];
  bindings: HairChainBinding[];
  headFrame: HeadFrame;
  skullSphereCenter: readonly [number, number, number];
  skullSphereRadius: number;
  hitRadius: number;
  maxDisplacement: number;
  lastHeadYaw: number;
  lastHeadPitch: number;
  lastHeadOffsetX: number;
  lastHeadOffsetY: number;
  timeSec: number;
}

const HAIR_HINT_RE = /hair|bangs|ponytail|twin|tail|braid|ribbon|ahoge|lock/i;
const MAX_SECTORS = 6;
const MIN_JOINTS = 4;
const MAX_JOINTS = 6;
const SECTOR_NAMES = [
  'back-center',
  'back-left',
  'back-right',
  'side-left',
  'side-right',
  'ponytail-tail',
] as const;

/**
 * HairDeck `vis/turn_preview.py` smoothstep yaw sweep over `3.0s`:
 * `+45°` (0.15→0.60s), hold, `-45°` (0.95→1.60s), hold, back to `0°` (2.15→2.65s).
 */
export function computeHeadTurnYawRad(timeSec: number): number {
  const maxYaw = Math.PI / 4;
  if (!Number.isFinite(timeSec) || timeSec <= 0.15 || timeSec >= 2.65) {
    return 0;
  }
  if (timeSec < 0.6) {
    return maxYaw * smoothstep(0.15, 0.6, timeSec);
  }
  if (timeSec < 0.95) {
    return maxYaw;
  }
  if (timeSec < 1.6) {
    return maxYaw * (1 - 2 * smoothstep(0.95, 1.6, timeSec));
  }
  if (timeSec < 2.15) {
    return -maxYaw;
  }
  return -maxYaw * (1 - smoothstep(2.15, 2.65, timeSec));
}

function rotatePointByHead(
  px: number,
  py: number,
  pz: number,
  pivot: readonly [number, number, number],
  yaw: number,
  pitch: number,
  offsetX: number,
  offsetY: number,
): [number, number, number] {
  const lx = px - pivot[0];
  const ly = py - pivot[1];
  const lz = pz - pivot[2];

  // Pitch around X
  const cp = Math.cos(pitch);
  const sp = Math.sin(pitch);
  const py1 = ly * cp - lz * sp;
  const pz1 = ly * sp + lz * cp;

  // Yaw around Y
  const cy = Math.cos(yaw);
  const sy = Math.sin(yaw);
  const rx = lx * cy + pz1 * sy;
  const rz = -lx * sy + pz1 * cy;

  return [pivot[0] + rx + offsetX, pivot[1] + py1 + offsetY, pivot[2] + rz];
}

function shortestArcQuat(
  ax: number,
  ay: number,
  az: number,
  bx: number,
  by: number,
  bz: number,
  out: Float32Array,
  offset: number,
): void {
  const aLen = Math.hypot(ax, ay, az);
  const bLen = Math.hypot(bx, by, bz);
  if (aLen < 1e-7 || bLen < 1e-7) {
    out[offset] = 0;
    out[offset + 1] = 0;
    out[offset + 2] = 0;
    out[offset + 3] = 1;
    return;
  }
  const ux = ax / aLen;
  const uy = ay / aLen;
  const uz = az / aLen;
  const vx = bx / bLen;
  const vy = by / bLen;
  const vz = bz / bLen;

  const dot = ux * vx + uy * vy + uz * vz;
  if (dot >= 1 - 1e-7) {
    out[offset] = 0;
    out[offset + 1] = 0;
    out[offset + 2] = 0;
    out[offset + 3] = 1;
    return;
  }
  if (dot <= -1 + 1e-6) {
    // Pick arbitrary orthogonal axis.
    let ox = 1;
    let oy = 0;
    let oz = 0;
    if (Math.abs(ux) > 0.9) {
      ox = 0;
      oy = 1;
      oz = 0;
    }
    const cx = uy * oz - uz * oy;
    const cy = uz * ox - ux * oz;
    const cz = ux * oy - uy * ox;
    const cLen = Math.hypot(cx, cy, cz) || 1;
    out[offset] = cx / cLen;
    out[offset + 1] = cy / cLen;
    out[offset + 2] = cz / cLen;
    out[offset + 3] = 0;
    return;
  }

  const cx = uy * vz - uz * vy;
  const cy = uz * vx - ux * vz;
  const cz = ux * vy - uy * vx;
  const w = 1 + dot;
  const qLen = Math.hypot(cx, cy, cz, w) || 1;
  out[offset] = cx / qLen;
  out[offset + 1] = cy / qLen;
  out[offset + 2] = cz / qLen;
  out[offset + 3] = w / qLen;
}

function rotateVecByQuat(
  qx: number,
  qy: number,
  qz: number,
  qw: number,
  vx: number,
  vy: number,
  vz: number,
): [number, number, number] {
  const tx = 2 * (qy * vz - qz * vy);
  const ty = 2 * (qz * vx - qx * vz);
  const tz = 2 * (qx * vy - qy * vx);
  return [
    vx + qw * tx + (qy * tz - qz * ty),
    vy + qw * ty + (qz * tx - qx * tz),
    vz + qw * tz + (qx * ty - qy * tx),
  ];
}

interface CandidateVertex {
  meshIndex: number;
  vertexIndex: number;
  x: number;
  y: number;
  z: number;
  sector: number;
}

function classifySector(
  x: number,
  y: number,
  z: number,
  skullCenter: readonly [number, number, number],
  neckY: number,
  faceWidthW: number,
): number | null {
  const dx = x - skullCenter[0];
  const dz = z - skullCenter[2];
  const angle = Math.atan2(dx, -dz);
  const absAngle = Math.abs(angle);
  if (absAngle > 2.35) return null;

  if (y < neckY - 0.12 * faceWidthW && absAngle <= 0.65) {
    return 5;
  }
  if (absAngle <= 0.45) return 0;
  if (angle < -0.45 && angle >= -1.25) return 1;
  if (angle > 0.45 && angle <= 1.25) return 2;
  if (angle < -1.25) return 3;
  return 4;
}

function buildChainFromSector(
  sectorIndex: number,
  verts: readonly CandidateVertex[],
  skullSphereCenter: readonly [number, number, number],
  minClearRadius: number,
  faceWidthW: number,
  hitRadius: number,
): HairSpringChain | null {
  if (verts.length < 4) return null;

  let minY = Infinity;
  let maxY = -Infinity;
  for (const v of verts) {
    if (v.y < minY) minY = v.y;
    if (v.y > maxY) maxY = v.y;
  }
  const spanY = maxY - minY;
  if (spanY < 0.25 * faceWidthW) return null;

  const jointCount =
    spanY >= 1.5 * faceWidthW ? MAX_JOINTS : spanY >= 0.85 * faceWidthW ? 5 : MIN_JOINTS;

  const sumX = new Float64Array(jointCount);
  const sumY = new Float64Array(jointCount);
  const sumZ = new Float64Array(jointCount);
  const counts = new Uint32Array(jointCount);

  for (const v of verts) {
    const normTop = (maxY - v.y) / spanY;
    const bin = Math.min(jointCount - 1, Math.max(0, Math.floor(normTop * jointCount)));
    sumX[bin] = sumX[bin]! + v.x;
    sumY[bin] = sumY[bin]! + v.y;
    sumZ[bin] = sumZ[bin]! + v.z;
    counts[bin] = counts[bin]! + 1;
  }

  const restPositions = new Float32Array(jointCount * 3);
  const filled: number[] = [];
  for (let j = 0; j < jointCount; j += 1) {
    if (counts[j]! > 0) {
      const inv = 1 / counts[j]!;
      restPositions[j * 3] = sumX[j]! * inv;
      restPositions[j * 3 + 1] = sumY[j]! * inv;
      restPositions[j * 3 + 2] = sumZ[j]! * inv;
      filled.push(j);
    }
  }
  if (filled.length < 2) return null;

  // Fill any empty bins via nearest-neighbor / linear interpolation between populated bins.
  for (let j = 0; j < jointCount; j += 1) {
    if (counts[j]! > 0) continue;
    let prev = -1;
    let next = -1;
    for (const f of filled) {
      if (f < j) prev = f;
      if (f > j && next === -1) next = f;
    }
    if (prev === -1) prev = next;
    if (next === -1) next = prev;
    const t = prev === next ? 0 : (j - prev) / (next - prev);
    restPositions[j * 3] =
      restPositions[prev * 3]! + (restPositions[next * 3]! - restPositions[prev * 3]!) * t;
    restPositions[j * 3 + 1] =
      restPositions[prev * 3 + 1]! +
      (restPositions[next * 3 + 1]! - restPositions[prev * 3 + 1]!) * t;
    restPositions[j * 3 + 2] =
      restPositions[prev * 3 + 2]! +
      (restPositions[next * 3 + 2]! - restPositions[prev * 3 + 2]!) * t;
  }

  const restLengths = new Float32Array(jointCount - 1);
  for (let s = 0; s < jointCount - 1; s += 1) {
    const dx = restPositions[(s + 1) * 3]! - restPositions[s * 3]!;
    const dy = restPositions[(s + 1) * 3 + 1]! - restPositions[s * 3 + 1]!;
    const dz = restPositions[(s + 1) * 3 + 2]! - restPositions[s * 3 + 2]!;
    restLengths[s] = Math.max(1e-4, Math.hypot(dx, dy, dz));
  }

  // Rigid leading-run anti-pop: joints starting inside collider stay rigidly attached to head.
  let root = 0;
  while (root < jointCount) {
    const d = Math.hypot(
      restPositions[root * 3]! - skullSphereCenter[0],
      restPositions[root * 3 + 1]! - skullSphereCenter[1],
      restPositions[root * 3 + 2]! - skullSphereCenter[2],
    );
    if (d > minClearRadius) break;
    root += 1;
  }
  const rigidLeadingCount = Math.max(1, Math.min(jointCount - 1, root));

  const segmentQuats = new Float32Array((jointCount - 1) * 4);
  for (let s = 0; s < jointCount - 1; s += 1) {
    segmentQuats[s * 4 + 3] = 1;
  }

  return {
    id: SECTOR_NAMES[sectorIndex] ?? `sector-${sectorIndex}`,
    sectorIndex,
    jointCount,
    restPositions,
    currentHeadPositions: new Float32Array(restPositions),
    currPositions: new Float32Array(restPositions),
    prevPositions: new Float32Array(restPositions),
    restLengths,
    rigidLeadingCount,
    segmentQuats,
    jointRadius: hitRadius,
  };
}

interface SegmentProjection {
  seg: number;
  u: number;
  dist: number;
}

function projectOntoChain(
  chain: HairSpringChain,
  px: number,
  py: number,
  pz: number,
): SegmentProjection {
  const segCount = chain.jointCount - 1;
  let bestSeg = 0;
  let bestU = 0;
  let bestDistSq = Infinity;

  for (let s = 0; s < segCount; s += 1) {
    const ax = chain.restPositions[s * 3]!;
    const ay = chain.restPositions[s * 3 + 1]!;
    const az = chain.restPositions[s * 3 + 2]!;
    const bx = chain.restPositions[(s + 1) * 3]!;
    const by = chain.restPositions[(s + 1) * 3 + 1]!;
    const bz = chain.restPositions[(s + 1) * 3 + 2]!;
    const abx = bx - ax;
    const aby = by - ay;
    const abz = bz - az;
    const abLenSq = abx * abx + aby * aby + abz * abz;
    const u =
      abLenSq > 1e-10
        ? Math.max(0, Math.min(1, ((px - ax) * abx + (py - ay) * aby + (pz - az) * abz) / abLenSq))
        : 0;
    const qx = ax + abx * u;
    const qy = ay + aby * u;
    const qz = az + abz * u;
    const dx = px - qx;
    const dy = py - qy;
    const dz = pz - qz;
    const dSq = dx * dx + dy * dy + dz * dz;
    if (dSq < bestDistSq) {
      bestDistSq = dSq;
      bestSeg = s;
      bestU = u;
    }
  }

  return { seg: bestSeg, u: bestU, dist: Math.sqrt(bestDistSq) };
}

function computeDualSegmentBlend(
  seg: number,
  u: number,
  segCount: number,
): { segA: number; segB: number; alphaA: number; alphaB: number } {
  if (segCount <= 1) {
    return { segA: 0, segB: 0, alphaA: 1, alphaB: 0 };
  }
  if (u < 0.5) {
    if (seg === 0) {
      return { segA: 0, segB: 0, alphaA: 1, alphaB: 0 };
    }
    const alphaA = 0.5 + u;
    return { segA: seg, segB: seg - 1, alphaA, alphaB: 1 - alphaA };
  }
  if (seg === segCount - 1) {
    return { segA: seg, segB: seg, alphaA: 1, alphaB: 0 };
  }
  const alphaA = 1.5 - u;
  return { segA: seg, segB: seg + 1, alphaA, alphaB: 1 - alphaA };
}

/**
 * Computes continuous dual-segment skin blend weights (`RAMP = 0.05 * W`) across a chain.
 * Exposed for unit verification of `C^0` continuity across segment joints.
 */
export function computeHairDualSegmentWeight(
  seg: number,
  u: number,
  segCount: number,
): { segA: number; segB: number; alphaA: number; alphaB: number } {
  return computeDualSegmentBlend(seg, u, segCount);
}

/**
 * Automatically groups non-face trailing hair vertices outside the calibrated skull ellipsoid
 * into up to 6 directional chains (4–6 joints each) with rigid leading-run anti-pop.
 */
export function buildHairSpringSimulation(
  meshes: readonly HairSpringInputMesh[],
  headFrame: HeadFrame,
  neckY: number,
  bounds: Bounds3,
): HairSpringSimulation {
  const W = headFrame.faceWidthW;
  const hitRadius = 0.02 * (W / 0.145);
  const skullSphereCenter = headFrame.skullCenter;
  const skullSphereRadius = 0.45 * W;
  const minClearRadius = skullSphereRadius + hitRadius;
  const maxDisplacement = 0.45 * W;
  const assignRadius = 0.45 * W;
  const rampLen = 0.05 * W;
  const frontConeZ = headFrame.faceCenter[2] + 0.18 * W;
  const lowerCutoffY = bounds.minY + bounds.height * 0.25;

  const sectorBuckets: CandidateVertex[][] = Array.from({ length: MAX_SECTORS }, () => []);
  const hasExplicitHairMesh = meshes.some(
    (m) => !m.isFace && (m.isHairHint === true || HAIR_HINT_RE.test(m.id)),
  );

  for (let mIdx = 0; mIdx < meshes.length; mIdx += 1) {
    const mesh = meshes[mIdx]!;
    if (mesh.isFace) continue;
    const isHair = mesh.isHairHint === true || HAIR_HINT_RE.test(mesh.id);
    if (hasExplicitHairMesh && !isHair) continue;
    const minMeshY = isHair ? Math.max(lowerCutoffY, neckY - 4.5 * W) : neckY + 0.1 * W;
    const maxRadial = isHair ? 4.5 * W : 2.2 * W;
    const pos = mesh.positions;
    const vCount = Math.floor(pos.length / 3);

    for (let vIdx = 0; vIdx < vCount; vIdx += 1) {
      const [x, y, z] = toCanonical(
        pos[vIdx * 3]!,
        pos[vIdx * 3 + 1]!,
        pos[vIdx * 3 + 2]!,
        mesh.upAxis,
      );
      if (!Number.isFinite(x) || !Number.isFinite(y) || !Number.isFinite(z)) continue;
      if (y < minMeshY || z > frontConeZ) continue;
      if (isInsideSkullEllipsoid(x, y, z, headFrame, 0)) continue;
      const radialXZ = Math.hypot(x - skullSphereCenter[0], z - skullSphereCenter[2]);
      if (radialXZ > maxRadial) continue;

      const sector = classifySector(x, y, z, skullSphereCenter, neckY, W);
      if (sector === null) continue;
      sectorBuckets[sector]!.push({ meshIndex: mIdx, vertexIndex: vIdx, x, y, z, sector });
    }
  }

  const chains: HairSpringChain[] = [];
  const sectorToChain = new Map<number, number>();
  for (let s = 0; s < MAX_SECTORS; s += 1) {
    const chain = buildChainFromSector(
      s,
      sectorBuckets[s]!,
      skullSphereCenter,
      minClearRadius,
      W,
      hitRadius,
    );
    if (!chain) continue;
    sectorToChain.set(s, chains.length);
    chains.push(chain);
  }

  const bindingsByMesh = new Map<
    number,
    {
      vertexIndices: number[];
      chainIndices: number[];
      segA: number[];
      segB: number[];
      alphaA: number[];
      alphaB: number[];
      rootWeight: number[];
    }
  >();

  for (let s = 0; s < MAX_SECTORS; s += 1) {
    const chainIdx = sectorToChain.get(s);
    if (chainIdx === undefined) continue;
    const chain = chains[chainIdx]!;
    const segCount = chain.jointCount - 1;
    const rigidBoundaryY = chain.restPositions[(chain.rigidLeadingCount - 1) * 3 + 1]!;

    for (const v of sectorBuckets[s]!) {
      const proj = projectOntoChain(chain, v.x, v.y, v.z);
      if (proj.dist > assignRadius) continue;

      const distBelowRigid = rigidBoundaryY - v.y;
      const meshRamp = hasExplicitHairMesh ? rampLen : Math.max(rampLen, 0.22 * W);
      const seamScale = hasExplicitHairMesh ? 1.0 : 0.35;
      const rootW = smoothstep(0, Math.max(1e-4, meshRamp), distBelowRigid) * seamScale;
      if (rootW <= 1e-5) continue;

      const blend = computeDualSegmentBlend(proj.seg, proj.u, segCount);
      let bucket = bindingsByMesh.get(v.meshIndex);
      if (!bucket) {
        bucket = {
          vertexIndices: [],
          chainIndices: [],
          segA: [],
          segB: [],
          alphaA: [],
          alphaB: [],
          rootWeight: [],
        };
        bindingsByMesh.set(v.meshIndex, bucket);
      }
      bucket.vertexIndices.push(v.vertexIndex);
      bucket.chainIndices.push(chainIdx);
      bucket.segA.push(blend.segA);
      bucket.segB.push(blend.segB);
      bucket.alphaA.push(blend.alphaA);
      bucket.alphaB.push(blend.alphaB);
      bucket.rootWeight.push(rootW);
    }
  }

  const bindings: HairChainBinding[] = [];
  for (const [meshIndex, data] of bindingsByMesh) {
    bindings.push({
      meshIndex,
      vertexIndices: new Uint32Array(data.vertexIndices),
      chainIndices: new Uint16Array(data.chainIndices),
      segA: new Uint8Array(data.segA),
      segB: new Uint8Array(data.segB),
      alphaA: new Float32Array(data.alphaA),
      alphaB: new Float32Array(data.alphaB),
      rootWeight: new Float32Array(data.rootWeight),
    });
  }

  return {
    chains,
    bindings,
    headFrame,
    skullSphereCenter,
    skullSphereRadius,
    hitRadius,
    maxDisplacement,
    lastHeadYaw: 0,
    lastHeadPitch: 0,
    lastHeadOffsetX: 0,
    lastHeadOffsetY: 0,
    timeSec: 0,
  };
}

function projectOutsideSphere(
  curr: Float32Array,
  j3: number,
  sphereCenter: readonly [number, number, number],
  minClearRadius: number,
): void {
  const dx = curr[j3]! - sphereCenter[0];
  const dy = curr[j3 + 1]! - sphereCenter[1];
  const dz = curr[j3 + 2]! - sphereCenter[2];
  const dist = Math.hypot(dx, dy, dz);
  if (dist >= minClearRadius) return;
  if (dist < 1e-7) {
    curr[j3] = sphereCenter[0];
    curr[j3 + 1] = sphereCenter[1];
    curr[j3 + 2] = sphereCenter[2] - minClearRadius;
    return;
  }
  const scale = minClearRadius / dist;
  curr[j3] = sphereCenter[0] + dx * scale;
  curr[j3 + 1] = sphereCenter[1] + dy * scale;
  curr[j3 + 2] = sphereCenter[2] + dz * scale;
}

function enforceBoneLength(curr: Float32Array, prev3: number, j3: number, targetLen: number): void {
  const dx = curr[j3]! - curr[prev3]!;
  const dy = curr[j3 + 1]! - curr[prev3 + 1]!;
  const dz = curr[j3 + 2]! - curr[prev3 + 2]!;
  const dist = Math.hypot(dx, dy, dz);
  if (dist < 1e-7) return;
  const scale = targetLen / dist;
  curr[j3] = curr[prev3]! + dx * scale;
  curr[j3 + 1] = curr[prev3 + 1]! + dy * scale;
  curr[j3 + 2] = curr[prev3 + 2]! + dz * scale;
}

/**
 * Advances all hair chains one Verlet integration step with bone-length projection,
 * head sphere collider push-out on non-leading-run joints, shortest-arc `rotdiff`,
 * and displacement clamp (`<= 0.45 * W` relative to the rigid head pose).
 */
export function stepHairSpring(
  sim: HairSpringSimulation,
  dt: number,
  headYaw: number,
  headPitch: number,
  headOffsetX: number,
  headOffsetY: number,
  drag = 0.4,
  stiffness = 42,
  gravity = 0.35,
): void {
  const clampedDt = Number.isFinite(dt) ? Math.max(0, Math.min(dt, 0.05)) : 0;
  const safeDrag = Number.isFinite(drag) ? Math.max(0, Math.min(drag, 0.99)) : 0.4;
  const safeStiff = Number.isFinite(stiffness) ? Math.max(0, stiffness) : 42;
  const safeGrav = Number.isFinite(gravity) ? gravity : 0.35;
  const dtSq = clampedDt * clampedDt;

  const pivot = sim.headFrame.skullCenter;
  const sphereCenter: readonly [number, number, number] = [
    sim.skullSphereCenter[0] + headOffsetX,
    sim.skullSphereCenter[1] + headOffsetY,
    sim.skullSphereCenter[2],
  ];

  sim.lastHeadYaw = headYaw;
  sim.lastHeadPitch = headPitch;
  sim.lastHeadOffsetX = headOffsetX;
  sim.lastHeadOffsetY = headOffsetY;
  sim.timeSec += clampedDt;

  for (const chain of sim.chains) {
    const { restPositions, currentHeadPositions, currPositions, prevPositions, restLengths } =
      chain;
    const minClearRadius = sim.skullSphereRadius + chain.jointRadius;

    // Update rigid head-transformed rest positions for all joints.
    for (let j = 0; j < chain.jointCount; j += 1) {
      const j3 = j * 3;
      const [hx, hy, hz] = rotatePointByHead(
        restPositions[j3]!,
        restPositions[j3 + 1]!,
        restPositions[j3 + 2]!,
        pivot,
        headYaw,
        headPitch,
        headOffsetX,
        headOffsetY,
      );
      currentHeadPositions[j3] = hx;
      currentHeadPositions[j3 + 1] = hy;
      currentHeadPositions[j3 + 2] = hz;
    }

    // Rigid leading-run stays locked to head to prevent frame-0 collider pop.
    for (let j = 0; j < chain.rigidLeadingCount; j += 1) {
      const j3 = j * 3;
      currPositions[j3] = currentHeadPositions[j3]!;
      currPositions[j3 + 1] = currentHeadPositions[j3 + 1]!;
      currPositions[j3 + 2] = currentHeadPositions[j3 + 2]!;
      prevPositions[j3] = currentHeadPositions[j3]!;
      prevPositions[j3 + 1] = currentHeadPositions[j3 + 1]!;
      prevPositions[j3 + 2] = currentHeadPositions[j3 + 2]!;
    }

    if (clampedDt > 0) {
      for (let j = chain.rigidLeadingCount; j < chain.jointCount; j += 1) {
        const j3 = j * 3;
        const cx = currPositions[j3]!;
        const cy = currPositions[j3 + 1]!;
        const cz = currPositions[j3 + 2]!;
        const vx = (cx - prevPositions[j3]!) * (1 - safeDrag);
        const vy = (cy - prevPositions[j3 + 1]!) * (1 - safeDrag);
        const vz = (cz - prevPositions[j3 + 2]!) * (1 - safeDrag);

        const fx = (currentHeadPositions[j3]! - cx) * safeStiff * dtSq;
        const fy = (currentHeadPositions[j3 + 1]! - cy) * safeStiff * dtSq - safeGrav * 0.05 * dtSq;
        const fz = (currentHeadPositions[j3 + 2]! - cz) * safeStiff * dtSq;

        prevPositions[j3] = cx;
        prevPositions[j3 + 1] = cy;
        prevPositions[j3 + 2] = cz;

        let nx = cx + vx + fx;
        let ny = cy + vy + fy;
        let nz = cz + vz + fz;
        if (!Number.isFinite(nx) || !Number.isFinite(ny) || !Number.isFinite(nz)) {
          nx = currentHeadPositions[j3]!;
          ny = currentHeadPositions[j3 + 1]!;
          nz = currentHeadPositions[j3 + 2]!;
        }
        currPositions[j3] = nx;
        currPositions[j3 + 1] = ny;
        currPositions[j3 + 2] = nz;

        // Bone-length constraint + sphere collider push-out (2 passes guarantee clearance).
        const prev3 = (j - 1) * 3;
        const targetLen = restLengths[j - 1]!;
        enforceBoneLength(currPositions, prev3, j3, targetLen);
        projectOutsideSphere(currPositions, j3, sphereCenter, minClearRadius);
        enforceBoneLength(currPositions, prev3, j3, targetLen);
        projectOutsideSphere(currPositions, j3, sphereCenter, minClearRadius);

        // Clamp displacement relative to rigid head pose to `<= maxDisplacement` (0.45 * W).
        const relX = currPositions[j3]! - currentHeadPositions[j3]!;
        const relY = currPositions[j3 + 1]! - currentHeadPositions[j3 + 1]!;
        const relZ = currPositions[j3 + 2]! - currentHeadPositions[j3 + 2]!;
        const relLen = Math.hypot(relX, relY, relZ);
        if (relLen > sim.maxDisplacement && relLen > 1e-7) {
          const clampScale = sim.maxDisplacement / relLen;
          currPositions[j3] = currentHeadPositions[j3]! + relX * clampScale;
          currPositions[j3 + 1] = currentHeadPositions[j3 + 1]! + relY * clampScale;
          currPositions[j3 + 2] = currentHeadPositions[j3 + 2]! + relZ * clampScale;
          projectOutsideSphere(currPositions, j3, sphereCenter, minClearRadius);
        }
      }
    }

    // Shortest-arc segment rotations from current rigid head dir -> simulated spring dir.
    for (let s = 0; s < chain.jointCount - 1; s += 1) {
      const a3 = s * 3;
      const b3 = (s + 1) * 3;
      shortestArcQuat(
        currentHeadPositions[b3]! - currentHeadPositions[a3]!,
        currentHeadPositions[b3 + 1]! - currentHeadPositions[a3 + 1]!,
        currentHeadPositions[b3 + 2]! - currentHeadPositions[a3 + 2]!,
        currPositions[b3]! - currPositions[a3]!,
        currPositions[b3 + 1]! - currPositions[a3 + 1]!,
        currPositions[b3 + 2]! - currPositions[a3 + 2]!,
        chain.segmentQuats,
        s * 4,
      );
    }
  }
}

/**
 * Applies dual-segment spring deformation offsets onto `basePositions` -> `outPositions`.
 * Safe for in-place use (`basePositions === outPositions`).
 */
export function applyHairSpringToMeshPositions(
  sim: HairSpringSimulation,
  meshIndex: number,
  basePositions: Float32Array,
  outPositions: Float32Array,
  upAxis: 'y' | 'z',
  blendWeight = 1,
  additive = false,
): void {
  if (!additive && outPositions !== basePositions) {
    outPositions.set(basePositions);
  }
  const safeWeight = Number.isFinite(blendWeight) ? Math.max(0, Math.min(1, blendWeight)) : 1;
  if (safeWeight <= 0) return;

  const binding = sim.bindings.find((b) => b.meshIndex === meshIndex);
  if (!binding) return;

  const pivot = sim.headFrame.skullCenter;
  const maxDisp = sim.maxDisplacement;

  for (let i = 0; i < binding.vertexIndices.length; i += 1) {
    const rw = binding.rootWeight[i]! * safeWeight;
    if (rw <= 1e-6) continue;

    const vIdx = binding.vertexIndices[i]!;
    const v3 = vIdx * 3;
    if (v3 + 2 >= basePositions.length) continue;

    const [bx, by, bz] = toCanonical(
      basePositions[v3]!,
      basePositions[v3 + 1]!,
      basePositions[v3 + 2]!,
      upAxis,
    );
    const [hx, hy, hz] = rotatePointByHead(
      bx,
      by,
      bz,
      pivot,
      sim.lastHeadYaw,
      sim.lastHeadPitch,
      sim.lastHeadOffsetX,
      sim.lastHeadOffsetY,
    );

    const chain = sim.chains[binding.chainIndices[i]!]!;
    const sA = binding.segA[i]!;
    const sB = binding.segB[i]!;
    const aA = binding.alphaA[i]!;
    const aB = binding.alphaB[i]!;

    const sA3 = sA * 3;
    const sA4 = sA * 4;
    const [rAx, rAy, rAz] = rotateVecByQuat(
      chain.segmentQuats[sA4]!,
      chain.segmentQuats[sA4 + 1]!,
      chain.segmentQuats[sA4 + 2]!,
      chain.segmentQuats[sA4 + 3]!,
      hx - chain.currentHeadPositions[sA3]!,
      hy - chain.currentHeadPositions[sA3 + 1]!,
      hz - chain.currentHeadPositions[sA3 + 2]!,
    );
    const pAx = chain.currPositions[sA3]! + rAx;
    const pAy = chain.currPositions[sA3 + 1]! + rAy;
    const pAz = chain.currPositions[sA3 + 2]! + rAz;

    let blendX = pAx;
    let blendY = pAy;
    let blendZ = pAz;
    if (aB > 1e-6) {
      const sB3 = sB * 3;
      const sB4 = sB * 4;
      const [rBx, rBy, rBz] = rotateVecByQuat(
        chain.segmentQuats[sB4]!,
        chain.segmentQuats[sB4 + 1]!,
        chain.segmentQuats[sB4 + 2]!,
        chain.segmentQuats[sB4 + 3]!,
        hx - chain.currentHeadPositions[sB3]!,
        hy - chain.currentHeadPositions[sB3 + 1]!,
        hz - chain.currentHeadPositions[sB3 + 2]!,
      );
      const pBx = chain.currPositions[sB3]! + rBx;
      const pBy = chain.currPositions[sB3 + 1]! + rBy;
      const pBz = chain.currPositions[sB3 + 2]! + rBz;
      blendX = pAx * aA + pBx * aB;
      blendY = pAy * aA + pBy * aB;
      blendZ = pAz * aA + pBz * aB;
    }

    let dx = blendX - hx;
    let dy = blendY - hy;
    let dz = blendZ - hz;
    const dLen = Math.hypot(dx, dy, dz);
    if (dLen > maxDisp && dLen > 1e-7) {
      const s = maxDisp / dLen;
      dx *= s;
      dy *= s;
      dz *= s;
    }
    if (!Number.isFinite(dx) || !Number.isFinite(dy) || !Number.isFinite(dz)) continue;

    if (additive) {
      const [ox, oy, oz] = toCanonical(
        outPositions[v3]!,
        outPositions[v3 + 1]!,
        outPositions[v3 + 2]!,
        upAxis,
      );
      const [wx, wy, wz] = fromCanonical(ox + dx * rw, oy + dy * rw, oz + dz * rw, upAxis);
      outPositions[v3] = wx;
      outPositions[v3 + 1] = wy;
      outPositions[v3 + 2] = wz;
    } else {
      const [wx, wy, wz] = fromCanonical(bx + dx * rw, by + dy * rw, bz + dz * rw, upAxis);
      outPositions[v3] = wx;
      outPositions[v3 + 1] = wy;
      outPositions[v3 + 2] = wz;
    }
  }
}

/**
 * Resets every chain back to exact rest coordinates with identity segment rotations
 * so frame-0 displacement is strictly `0.0`.
 */
export function resetHairSpringSimulation(sim: HairSpringSimulation): void {
  for (const chain of sim.chains) {
    chain.currPositions.set(chain.restPositions);
    chain.prevPositions.set(chain.restPositions);
    chain.currentHeadPositions.set(chain.restPositions);
    chain.segmentQuats.fill(0);
    for (let s = 0; s < chain.jointCount - 1; s += 1) {
      chain.segmentQuats[s * 4 + 3] = 1;
    }
  }
  sim.lastHeadYaw = 0;
  sim.lastHeadPitch = 0;
  sim.lastHeadOffsetX = 0;
  sim.lastHeadOffsetY = 0;
  sim.timeSec = 0;
}

/**
 * Helper for creating a default `HeadFrame` when callers only have neck/height anchors.
 */
export { estimateHeadFrame };
