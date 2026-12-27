import type { BufferGeometry } from 'three';
import { smoothstep } from './meshMath';

export interface ArmSidePose {
  shoulderX: number;
  shoulderY: number;
  shoulderZ: number;
  dirX: number;
  dirY: number;
  dirZ: number;
  armLength: number;
  shoulderDropAngle: number;
  elbowInwardAngle: number;
  handCenterZ: number;
  handZHalfSpan: number;
}

export interface ArmSegmentationInputMesh {
  geo: BufferGeometry;
  isFace: boolean;
  upAxis: 'y' | 'z';
  basePositions: Float32Array;
  armMaskL: Float32Array;
  armMaskR: Float32Array;
  armAlongL: Float32Array;
  armAlongR: Float32Array;
}

export interface ArmSegmentationResult {
  shoulderY: number;
  shoulderOffsetX: number;
  hipHalfWidth: number;
  bodyContour: Float32Array;
  leftArm: ArmSidePose;
  rightArm: ArmSidePose;
}

export interface ArmSegmentationCache {
  signature: string;
  perMeshTags: Int8Array[];
  vertToNode: Int32Array[];
  nodeCount: number;
  offsets: Uint32Array;
  adj: Int32Array;
}

function buildTopologySignature(meshes: readonly ArmSegmentationInputMesh[]): string {
  let sig = '';
  for (let i = 0; i < meshes.length; i += 1) {
    const m = meshes[i]!;
    const vCount = Math.floor(m.basePositions.length / 3);
    const idxCount = m.geo.getIndex()?.count ?? 0;
    if (i > 0) sig += '|';
    sig += `${m.isFace ? 'F' : 'B'}:${vCount}:${idxCount}`;
  }
  return sig;
}

export const BODY_CONTOUR_BINS = 12;
export const BODY_CONTOUR_Y_MIN = 0.36;
export const BODY_CONTOUR_Y_MAX = 0.72;

/**
 * Evaluates the smoothed non-arm body lateral half-width at canonical height `y` via linear
 * interpolation across the 12 anatomical contour bins (`0.36..0.72 * anatHeight`).
 */
export function sampleBodyContour(
  contour: Float32Array,
  y: number,
  minY: number,
  anatHeight: number,
): number {
  const n = contour.length;
  if (n === 0) return anatHeight * 0.11;
  const yNorm = (y - minY) / Math.max(anatHeight, 0.001);
  const t = Math.max(
    0,
    Math.min(1, (yNorm - BODY_CONTOUR_Y_MIN) / (BODY_CONTOUR_Y_MAX - BODY_CONTOUR_Y_MIN)),
  );
  const f = t * (n - 1);
  const lo = Math.floor(f);
  const hi = Math.min(n - 1, lo + 1);
  const frac = f - lo;
  return contour[lo]! * (1 - frac) + contour[hi]! * frac;
}

interface RawArmRay {
  shoulderX: number;
  shoulderY: number;
  shoulderZ: number;
  dirX: number;
  dirY: number;
  dirZ: number;
  armLength: number;
  valid: boolean;
}

function makeFallbackArm(
  sideSign: -1 | 1,
  centerX: number,
  centerZ: number,
  shoulderY: number,
  shoulderOffsetX: number,
  anatHeight: number,
): ArmSidePose {
  return {
    shoulderX: centerX + sideSign * shoulderOffsetX,
    shoulderY,
    shoulderZ: centerZ,
    dirX: sideSign * 0.5,
    dirY: -0.866,
    dirZ: 0,
    armLength: anatHeight * 0.34,
    shoulderDropAngle: 0,
    elbowInwardAngle: 0,
    handCenterZ: centerZ,
    handZHalfSpan: anatHeight * 0.03,
  };
}

function packGridKey(x: number, y: number, z: number, invCell: number): number {
  const qx = Math.max(-4000, Math.min(4000, Math.round(x * invCell))) + 4096;
  const qy = Math.max(-4000, Math.min(4000, Math.round(y * invCell))) + 4096;
  const qz = Math.max(-4000, Math.min(4000, Math.round(z * invCell))) + 4096;
  return qx * 67_108_864 + qy * 8_192 + qz;
}

function projectToArm(
  x: number,
  y: number,
  z: number,
  ray: RawArmRay,
  sideSign: -1 | 1,
): { along: number; perpXY: number; outerPerpXY: number; perpZ: number } {
  const rx = x - ray.shoulderX;
  const ry = y - ray.shoulderY;
  const rz = z - ray.shoulderZ;
  const along = rx * ray.dirX + ry * ray.dirY + rz * ray.dirZ;
  // Signed front-view perpendicular offset: >0 is outer/deltoid side, <0 is inner/ribcage side.
  const dirXyLen = Math.max(Math.hypot(ray.dirX, ray.dirY), 1e-4);
  const outerPerpXY = sideSign * (rx * (-ray.dirY / dirXyLen) + ry * (ray.dirX / dirXyLen));
  const perpXY = Math.abs(outerPerpXY);
  const perpZ = Math.abs(rz - along * ray.dirZ);
  return { along, perpXY, outerPerpXY, perpZ };
}

/**
 * Fits the anatomical shoulder pivot and arm bone ray for one side directly from the character's
 * lateral arm cloud (handles A-pose, T-pose, Girl/Lady/Male archetypes, and tall hats/bunny ears).
 */
function fitRawArmRay(
  meshes: readonly ArmSegmentationInputMesh[],
  sideSign: -1 | 1,
  minY: number,
  anatHeight: number,
  centerX: number,
  centerZ: number,
  shoulderY: number,
  approxShoulderX: number,
): RawArmRay {
  const defaultShoulderX = centerX + sideSign * approxShoulderX;
  const latMin = approxShoulderX + anatHeight * 0.055;
  const yLo = minY + anatHeight * 0.36;
  const yHi = shoulderY + anatHeight * 0.04;
  const zBand = anatHeight * 0.145;

  let maxLat = 0;
  for (const m of meshes) {
    if (m.isFace) continue;
    const pos = m.basePositions;
    const isZUp = m.upAxis === 'z';
    for (let i = 0; i < pos.length; i += 3) {
      const x = pos[i]!;
      const y = isZUp ? pos[i + 2]! : pos[i + 1]!;
      const z = isZUp ? -pos[i + 1]! : pos[i + 2]!;
      if (y < yLo || y > yHi || Math.abs(z - centerZ) > zBand) continue;
      const lat = (x - centerX) * sideSign;
      if (lat > latMin && lat > maxLat) {
        maxLat = lat;
      }
    }
  }

  if (maxLat < approxShoulderX + anatHeight * 0.08) {
    return {
      shoulderX: defaultShoulderX,
      shoulderY,
      shoulderZ: centerZ,
      dirX: sideSign * 0.5,
      dirY: -0.866,
      dirZ: 0,
      armLength: anatHeight * 0.34,
      valid: false,
    };
  }

  const outerLatThreshold = approxShoulderX + (maxLat - approxShoulderX) * 0.78;
  let handXSum = 0;
  let handYSum = 0;
  let handZSum = 0;
  let handCount = 0;
  let shoulderZSum = 0;
  let shoulderZCount = 0;

  for (const m of meshes) {
    if (m.isFace) continue;
    const pos = m.basePositions;
    const isZUp = m.upAxis === 'z';
    for (let i = 0; i < pos.length; i += 3) {
      const x = pos[i]!;
      const y = isZUp ? pos[i + 2]! : pos[i + 1]!;
      const z = isZUp ? -pos[i + 1]! : pos[i + 2]!;
      if (y < yLo || y > yHi || Math.abs(z - centerZ) > zBand) continue;
      const lat = (x - centerX) * sideSign;
      if (lat >= outerLatThreshold) {
        handXSum += x;
        handYSum += y;
        handZSum += z;
        handCount += 1;
      }
      if (
        lat >= approxShoulderX * 0.85 &&
        lat <= approxShoulderX + anatHeight * 0.055 &&
        Math.abs(y - shoulderY) <= anatHeight * 0.055
      ) {
        shoulderZSum += z;
        shoulderZCount += 1;
      }
    }
  }

  if (handCount === 0) {
    return {
      shoulderX: defaultShoulderX,
      shoulderY,
      shoulderZ: centerZ,
      dirX: sideSign * 0.5,
      dirY: -0.866,
      dirZ: 0,
      armLength: anatHeight * 0.34,
      valid: false,
    };
  }

  const handX = handXSum / handCount;
  const handY = handYSum / handCount;
  const handZ = handZSum / handCount;
  // Pin humeral head at true Bip001_UpperArm lateral offset (0.068..0.082 * anatHeight) so the
  // entire upper arm rotates straight from the shoulder joint with zero mid-bicep bend.
  let shoulderX = defaultShoulderX;
  let shoulderZ = shoulderZCount >= 3 ? shoulderZSum / shoulderZCount : centerZ;

  const midY = (shoulderY + handY) * 0.5;
  if (shoulderY - handY >= anatHeight * 0.14) {
    let upX = 0;
    let upY = 0;
    let upZ = 0;
    let upCnt = 0;
    let loX = 0;
    let loY = 0;
    let loZ = 0;
    let loCnt = 0;
    const initDx = handX - defaultShoulderX;
    const initDy = handY - shoulderY;
    const initLen = Math.max(Math.hypot(initDx, initDy), 1e-4);
    const nx = -initDy / initLen;
    const ny = initDx / initLen;

    for (const m of meshes) {
      if (m.isFace) continue;
      const pos = m.basePositions;
      const isZUp = m.upAxis === 'z';
      for (let i = 0; i < pos.length; i += 3) {
        const x = pos[i]!;
        const y = isZUp ? pos[i + 2]! : pos[i + 1]!;
        const z = isZUp ? -pos[i + 1]! : pos[i + 2]!;
        if (y < handY || y > shoulderY - anatHeight * 0.03 || Math.abs(z - centerZ) > zBand) {
          continue;
        }
        const lat = (x - centerX) * sideSign;
        if (lat < approxShoulderX + anatHeight * 0.05) continue;
        const perp = Math.abs((x - defaultShoulderX) * nx + (y - shoulderY) * ny);
        if (perp > anatHeight * 0.05) continue;
        if (y >= midY) {
          upX += x;
          upY += y;
          upZ += z;
          upCnt += 1;
        } else {
          loX += x;
          loY += y;
          loZ += z;
          loCnt += 1;
        }
      }
    }

    if (upCnt >= 8 && loCnt >= 8) {
      const ux = upX / upCnt;
      const uy = upY / upCnt;
      const uz = upZ / upCnt;
      const lx = loX / loCnt;
      const ly = loY / loCnt;
      const lz = loZ / loCnt;
      const spanY = uy - ly;
      if (spanY >= anatHeight * 0.05) {
        const t = (shoulderY - uy) / spanY;
        const estX = ux + (ux - lx) * t;
        const estZ = uz + (uz - lz) * t;
        const estLat = (estX - centerX) * sideSign;
        const clampedLat = Math.max(anatHeight * 0.066, Math.min(anatHeight * 0.084, estLat));
        shoulderX = centerX + sideSign * clampedLat;
        shoulderZ = Math.max(
          centerZ - anatHeight * 0.045,
          Math.min(centerZ + anatHeight * 0.045, estZ),
        );
      }
    }
  }

  const vx = handX - shoulderX;
  const vy = handY - shoulderY;
  const vz = handZ - shoulderZ;
  const rawLen = Math.max(Math.hypot(vx, vy, vz), 0.01);
  const armLength = Math.max(anatHeight * 0.28, Math.min(anatHeight * 0.46, rawLen));
  return {
    shoulderX,
    shoulderY,
    shoulderZ,
    dirX: vx / rawLen,
    dirY: vy / rawLen,
    dirZ: vz / rawLen,
    armLength,
    valid: true,
  };
}

interface WeldedBfsResult {
  perMeshTags: Int8Array[];
  vertToNode: Int32Array[];
  nodeCount: number;
  offsets: Uint32Array;
  adj: Int32Array;
}

/**
 * Welds split UV/normal seams within a height-proportional grid across all non-face indexed meshes
 * and runs a geodesic BFS from each hand inward to the shoulder cut plane, plus a strict island
 * pass for wrist cuffs / bracelets. Body parts separated by the torso-to-arm air gap (hips, waist,
 * belt, side-chest, skirts, capes, hair) are never reached and receive zero arm weight.
 */
function classifyArmVerticesWeldedBfs(
  meshes: readonly ArmSegmentationInputMesh[],
  leftRay: RawArmRay,
  rightRay: RawArmRay,
  anatHeight: number,
  centerX: number,
  shoulderY: number,
  approxShoulderX: number,
): WeldedBfsResult {
  const perMeshTags = meshes.map((m) => new Int8Array(Math.floor(m.basePositions.length / 3)));

  // 1. Height-proportional spatial weld (~2.5mm for a 1.56m character) across all non-face meshes.
  const weldCell = Math.max(0.001, Math.min(0.008, anatHeight * 0.0016));
  const invCell = 1 / weldCell;
  const keyToNode = new Map<number, number>();
  const vertToNode: Int32Array[] = [];
  const nodeSumX: number[] = [];
  const nodeSumY: number[] = [];
  const nodeSumZ: number[] = [];
  const nodeCnt: number[] = [];

  for (let mi = 0; mi < meshes.length; mi += 1) {
    const m = meshes[mi]!;
    const vCount = Math.floor(m.basePositions.length / 3);
    const mapArr = new Int32Array(vCount).fill(-1);
    vertToNode.push(mapArr);
    if (m.isFace) continue;
    const pos = m.basePositions;
    const isZUp = m.upAxis === 'z';
    for (let i = 0; i < vCount; i += 1) {
      const i3 = i * 3;
      const x = pos[i3]!;
      const y = isZUp ? pos[i3 + 2]! : pos[i3 + 1]!;
      const z = isZUp ? -pos[i3 + 1]! : pos[i3 + 2]!;
      const key = packGridKey(x, y, z, invCell);
      let nid = keyToNode.get(key);
      if (nid === undefined) {
        nid = nodeCnt.length;
        keyToNode.set(key, nid);
        nodeSumX.push(x);
        nodeSumY.push(y);
        nodeSumZ.push(z);
        nodeCnt.push(1);
      } else {
        nodeSumX[nid] = nodeSumX[nid]! + x;
        nodeSumY[nid] = nodeSumY[nid]! + y;
        nodeSumZ[nid] = nodeSumZ[nid]! + z;
        nodeCnt[nid] = nodeCnt[nid]! + 1;
      }
      mapArr[i] = nid;
    }
  }

  const nodeCount = nodeCnt.length;
  if (nodeCount === 0) {
    return {
      perMeshTags,
      vertToNode,
      nodeCount: 0,
      offsets: new Uint32Array(0),
      adj: new Int32Array(0),
    };
  }

  const nodeX = new Float32Array(nodeCount);
  const nodeY = new Float32Array(nodeCount);
  const nodeZ = new Float32Array(nodeCount);
  for (let u = 0; u < nodeCount; u += 1) {
    const inv = 1 / nodeCnt[u]!;
    nodeX[u] = nodeSumX[u]! * inv;
    nodeY[u] = nodeSumY[u]! * inv;
    nodeZ[u] = nodeSumZ[u]! * inv;
  }

  // 2. Build CSR adjacency list from triangle indices (O(T)).
  const degree = new Uint32Array(nodeCount);
  let totalEdgeEntries = 0;
  for (let mi = 0; mi < meshes.length; mi += 1) {
    const m = meshes[mi]!;
    if (m.isFace) continue;
    const idxAttr = m.geo.getIndex();
    if (!idxAttr) continue;
    const idxArr = idxAttr.array;
    const vMap = vertToNode[mi]!;
    for (let t = 0; t + 2 < idxArr.length; t += 3) {
      const a = vMap[idxArr[t]!]!;
      const b = vMap[idxArr[t + 1]!]!;
      const c = vMap[idxArr[t + 2]!]!;
      if (a >= 0 && b >= 0 && a !== b) {
        degree[a]! += 1;
        degree[b]! += 1;
        totalEdgeEntries += 2;
      }
      if (b >= 0 && c >= 0 && b !== c) {
        degree[b]! += 1;
        degree[c]! += 1;
        totalEdgeEntries += 2;
      }
      if (c >= 0 && a >= 0 && c !== a) {
        degree[c]! += 1;
        degree[a]! += 1;
        totalEdgeEntries += 2;
      }
    }
  }

  const offsets = new Uint32Array(nodeCount + 1);
  for (let u = 0; u < nodeCount; u += 1) {
    offsets[u + 1] = offsets[u]! + degree[u]!;
  }
  const adj = new Int32Array(totalEdgeEntries);
  const writePtr = new Uint32Array(offsets);
  for (let mi = 0; mi < meshes.length; mi += 1) {
    const m = meshes[mi]!;
    if (m.isFace) continue;
    const idxAttr = m.geo.getIndex();
    if (!idxAttr) continue;
    const idxArr = idxAttr.array;
    const vMap = vertToNode[mi]!;
    const addUndirected = (u: number, v: number) => {
      adj[writePtr[u]!] = v;
      writePtr[u]! += 1;
      adj[writePtr[v]!] = u;
      writePtr[v]! += 1;
    };
    for (let t = 0; t + 2 < idxArr.length; t += 3) {
      const a = vMap[idxArr[t]!]!;
      const b = vMap[idxArr[t + 1]!]!;
      const c = vMap[idxArr[t + 2]!]!;
      if (a >= 0 && b >= 0 && a !== b) addUndirected(a, b);
      if (b >= 0 && c >= 0 && b !== c) addUndirected(b, c);
      if (c >= 0 && a >= 0 && c !== a) addUndirected(c, a);
    }
  }

  const nodeTag = new Int8Array(nodeCount);
  const queue = new Int32Array(nodeCount);
  const maxYCut = shoulderY + anatHeight * 0.048;
  const minLatCut = approxShoulderX * 0.92;
  const maxPerpXY = anatHeight * 0.072;
  const maxPerpZ = anatHeight * 0.075;
  const minAlongCut = -anatHeight * 0.01;
  const shoulderCapPerpXY = anatHeight * 0.046;
  const shoulderCapMinY = shoulderY - anatHeight * 0.068;

  const floodSide = (ray: RawArmRay, sideSign: -1 | 1) => {
    if (!ray.valid) return;
    let head = 0;
    let tail = 0;
    const seedMinLat = approxShoulderX + anatHeight * 0.07;
    const seedMinAlong = ray.armLength * 0.5;
    const seedMaxAlong = ray.armLength * 1.28;
    const seedMaxPerpXY = anatHeight * 0.06;
    const seedMaxPerpZ = anatHeight * 0.065;

    for (let u = 0; u < nodeCount; u += 1) {
      if (nodeTag[u] !== 0) continue;
      const lat = (nodeX[u]! - centerX) * sideSign;
      if (lat < seedMinLat || nodeY[u]! > maxYCut) continue;
      const { along, perpXY, perpZ } = projectToArm(nodeX[u]!, nodeY[u]!, nodeZ[u]!, ray, sideSign);
      if (
        along >= seedMinAlong &&
        along <= seedMaxAlong &&
        perpXY <= seedMaxPerpXY &&
        perpZ <= seedMaxPerpZ
      ) {
        nodeTag[u] = sideSign;
        queue[tail] = u;
        tail += 1;
      }
    }

    const innerRibGuard = -anatHeight * 0.036;
    while (head < tail) {
      const u = queue[head]!;
      head += 1;
      const start = offsets[u]!;
      const end = offsets[u + 1]!;
      for (let e = start; e < end; e += 1) {
        const v = adj[e]!;
        if (nodeTag[v] !== 0) continue;
        const vy = nodeY[v]!;
        if (vy > maxYCut) continue;
        const lat = (nodeX[v]! - centerX) * sideSign;
        if (lat < minLatCut) continue;
        const { along, perpXY, outerPerpXY, perpZ } = projectToArm(
          nodeX[v]!,
          vy,
          nodeZ[v]!,
          ray,
          sideSign,
        );
        // Near the shoulder/upper-arm, guard the ribcage-facing underside (outerPerpXY < -3.6% h)
        // so BFS wraps cleanly over the deltoid & inner bicep without ever entering side-chest/boob.
        const nearSocket = along < ray.armLength * 0.16;
        const effMaxPerpXY = nearSocket ? shoulderCapPerpXY : maxPerpXY;
        if (nearSocket && vy < shoulderCapMinY) continue;
        if (along < ray.armLength * 0.45 && outerPerpXY < innerRibGuard) continue;
        if (
          along >= minAlongCut &&
          along <= ray.armLength * 1.3 &&
          perpXY <= effMaxPerpXY &&
          perpZ <= maxPerpZ
        ) {
          nodeTag[v] = sideSign;
          queue[tail] = v;
          tail += 1;
        }
      }
    }

    // Promote compact disconnected arm accessories (wrist cuffs, floating bracelets, separate gloves)
    // ONLY when the entire connected island stays tightly inside the arm capsule and touches the arm's
    // 3.5cm neighborhood (so hip belts, buckles, tails, and skirts are never promoted).
    const proxCell = 1 / Math.max(anatHeight * 0.028, 0.025);
    const armProxCells = new Set<number>();
    for (let u = 0; u < nodeCount; u += 1) {
      if (nodeTag[u] === sideSign) {
        armProxCells.add(packGridKey(nodeX[u]!, nodeY[u]!, nodeZ[u]!, proxCell));
      }
    }
    if (armProxCells.size === 0) return;

    const visitedComp = new Uint8Array(nodeCount);
    const compNodes: number[] = [];
    for (let u = 0; u < nodeCount; u += 1) {
      if (nodeTag[u] !== 0 || visitedComp[u] !== 0) continue;
      const lat0 = (nodeX[u]! - centerX) * sideSign;
      if (lat0 < approxShoulderX * 1.15 || nodeY[u]! > shoulderY + anatHeight * 0.03) continue;
      const p0 = projectToArm(nodeX[u]!, nodeY[u]!, nodeZ[u]!, ray, sideSign);
      if (
        p0.along < ray.armLength * 0.12 ||
        p0.along > ray.armLength * 1.25 ||
        p0.perpXY > anatHeight * 0.06 ||
        p0.perpZ > anatHeight * 0.065
      ) {
        continue;
      }

      // Flood this unvisited disconnected island; abort if it ever exits the tight arm capsule.
      compNodes.length = 0;
      let cHead = 0;
      let cTail = 0;
      let validIsland = true;
      let nearArm = false;
      visitedComp[u] = 1;
      queue[cTail] = u;
      cTail += 1;

      while (cHead < cTail) {
        const cur = queue[cHead]!;
        cHead += 1;
        compNodes.push(cur);
        const cx = nodeX[cur]!;
        const cy = nodeY[cur]!;
        const cz = nodeZ[cur]!;
        const cLat = (cx - centerX) * sideSign;
        const cp = projectToArm(cx, cy, cz, ray, sideSign);
        if (
          cLat < approxShoulderX * 1.12 ||
          cy > shoulderY + anatHeight * 0.035 ||
          cp.along < ray.armLength * 0.08 ||
          cp.along > ray.armLength * 1.28 ||
          cp.perpXY > anatHeight * 0.062 ||
          cp.perpZ > anatHeight * 0.068
        ) {
          validIsland = false;
        }
        if (!nearArm && armProxCells.has(packGridKey(cx, cy, cz, proxCell))) {
          nearArm = true;
        }
        const start = offsets[cur]!;
        const end = offsets[cur + 1]!;
        for (let e = start; e < end; e += 1) {
          const nb = adj[e]!;
          if (nodeTag[nb] !== 0) {
            // Adjacent to an already-rejected boundary -> treat as connected to body, not a floating cuff.
            if (nodeTag[nb] !== sideSign) validIsland = false;
            continue;
          }
          if (visitedComp[nb] !== 0) continue;
          visitedComp[nb] = 1;
          queue[cTail] = nb;
          cTail += 1;
        }
      }

      if (validIsland && nearArm) {
        for (let k = 0; k < compNodes.length; k += 1) {
          nodeTag[compNodes[k]!] = sideSign;
        }
      }
    }
  };

  floodSide(leftRay, -1);
  floodSide(rightRay, 1);

  for (let mi = 0; mi < meshes.length; mi += 1) {
    const m = meshes[mi]!;
    if (m.isFace) continue;
    const vMap = vertToNode[mi]!;
    const tags = perMeshTags[mi]!;
    for (let i = 0; i < tags.length; i += 1) {
      const nid = vMap[i]!;
      if (nid >= 0) tags[i] = nodeTag[nid]!;
    }
  }
  return { perMeshTags, vertToNode, nodeCount, offsets, adj };
}

/**
 * Spatial capsule fallback for non-indexed synthetic geometries (without triangle connectivity).
 */
function classifyArmVerticesFallback(
  meshes: readonly ArmSegmentationInputMesh[],
  leftRay: RawArmRay,
  rightRay: RawArmRay,
  anatHeight: number,
  centerX: number,
  shoulderY: number,
  approxShoulderX: number,
): Int8Array[] {
  const maxYCut = shoulderY + anatHeight * 0.055;
  const minLatCut = approxShoulderX * 0.92;
  const maxPerpXY = anatHeight * 0.058;
  const maxPerpZ = anatHeight * 0.068;
  const minAlongCut = -anatHeight * 0.018;

  return meshes.map((m) => {
    const vCount = Math.floor(m.basePositions.length / 3);
    const tags = new Int8Array(vCount);
    if (m.isFace) return tags;
    const pos = m.basePositions;
    const isZUp = m.upAxis === 'z';
    for (let i = 0; i < vCount; i += 1) {
      const i3 = i * 3;
      const x = pos[i3]!;
      const y = isZUp ? pos[i3 + 2]! : pos[i3 + 1]!;
      const z = isZUp ? -pos[i3 + 1]! : pos[i3 + 2]!;
      if (y > maxYCut) continue;
      const dx = x - centerX;
      const sideSign: -1 | 1 = dx < 0 ? -1 : 1;
      const ray = sideSign < 0 ? leftRay : rightRay;
      if (!ray.valid) continue;
      const lat = dx * sideSign;
      if (lat < minLatCut) continue;
      const { along, perpXY, perpZ } = projectToArm(x, y, z, ray, sideSign);
      if (
        along >= minAlongCut &&
        along <= ray.armLength * 1.25 &&
        perpXY <= maxPerpXY &&
        perpZ <= maxPerpZ
      ) {
        tags[i] = sideSign;
      }
    }
    return tags;
  });
}

interface BodyContourStats {
  hipHalfWidth: number;
  bodyContour: Float32Array;
}

function measureNonArmBodyContour(
  meshes: readonly ArmSegmentationInputMesh[],
  perMeshTags: readonly Int8Array[],
  minY: number,
  anatHeight: number,
  centerX: number,
  centerZ: number,
): BodyContourStats {
  const minWidth = anatHeight * 0.075;
  const maxWidth = anatHeight * 0.165;
  const zBand = anatHeight * 0.135;
  const leftBins: number[][] = Array.from({ length: BODY_CONTOUR_BINS }, () => []);
  const rightBins: number[][] = Array.from({ length: BODY_CONTOUR_BINS }, () => []);
  const span = BODY_CONTOUR_Y_MAX - BODY_CONTOUR_Y_MIN;

  for (let mi = 0; mi < meshes.length; mi += 1) {
    const m = meshes[mi]!;
    if (m.isFace) continue;
    const pos = m.basePositions;
    const tags = perMeshTags[mi]!;
    const isZUp = m.upAxis === 'z';
    for (let i = 0; i < tags.length; i += 1) {
      if (tags[i] !== 0) continue;
      const i3 = i * 3;
      const x = pos[i3]!;
      const y = isZUp ? pos[i3 + 2]! : pos[i3 + 1]!;
      const z = isZUp ? -pos[i3 + 1]! : pos[i3 + 2]!;
      const yNorm = (y - minY) / Math.max(anatHeight, 0.001);
      if (
        yNorm < BODY_CONTOUR_Y_MIN ||
        yNorm > BODY_CONTOUR_Y_MAX ||
        Math.abs(z - centerZ) > zBand
      ) {
        continue;
      }
      const dx = x - centerX;
      const absX = Math.abs(dx);
      if (absX > anatHeight * 0.22) continue;
      const bi = Math.min(
        BODY_CONTOUR_BINS - 1,
        Math.max(0, Math.floor(((yNorm - BODY_CONTOUR_Y_MIN) / span) * BODY_CONTOUR_BINS)),
      );
      if (dx < 0) leftBins[bi]!.push(absX);
      else rightBins[bi]!.push(absX);
    }
  }

  const p96 = (arr: number[]): number | null => {
    if (arr.length === 0) return null;
    arr.sort((a, b) => a - b);
    return arr[Math.min(arr.length - 1, Math.floor(arr.length * 0.96))]!;
  };

  const raw = new Float32Array(BODY_CONTOUR_BINS);
  const hasBin = new Uint8Array(BODY_CONTOUR_BINS);
  for (let b = 0; b < BODY_CONTOUR_BINS; b += 1) {
    const l = p96(leftBins[b]!);
    const r = p96(rightBins[b]!);
    // Use the narrower side so an asymmetric hanging sleeve, cape, or weapon never inflates the contour.
    const val = l !== null && r !== null ? Math.min(l, r) : (l ?? r);
    if (val !== null) {
      raw[b] = Math.max(minWidth, Math.min(maxWidth, val));
      hasBin[b] = 1;
    }
  }

  // Linearly interpolate sparse/empty bins between nearest occupied neighbors so narrow waists
  // between chest and hips are never artificially inflated by flat nearest-bin copy.
  for (let b = 0; b < BODY_CONTOUR_BINS; b += 1) {
    if (hasBin[b]) continue;
    let loIdx = -1;
    for (let k = b - 1; k >= 0; k -= 1) {
      if (hasBin[k]) {
        loIdx = k;
        break;
      }
    }
    let hiIdx = -1;
    for (let k = b + 1; k < BODY_CONTOUR_BINS; k += 1) {
      if (hasBin[k]) {
        hiIdx = k;
        break;
      }
    }
    if (loIdx >= 0 && hiIdx >= 0) {
      const t = (b - loIdx) / (hiIdx - loIdx);
      raw[b] = raw[loIdx]! * (1 - t) + raw[hiIdx]! * t;
    } else if (loIdx >= 0) {
      raw[b] = raw[loIdx]!;
    } else if (hiIdx >= 0) {
      raw[b] = raw[hiIdx]!;
    } else {
      raw[b] = anatHeight * 0.11;
    }
  }

  // 3-tap [0.2, 0.6, 0.2] smoothing produces a C1-friendly contour curve along thigh -> hip -> waist.
  const bodyContour = new Float32Array(BODY_CONTOUR_BINS);
  for (let b = 0; b < BODY_CONTOUR_BINS; b += 1) {
    const prev = raw[Math.max(0, b - 1)]!;
    const cur = raw[b]!;
    const next = raw[Math.min(BODY_CONTOUR_BINS - 1, b + 1)]!;
    bodyContour[b] = prev * 0.2 + cur * 0.6 + next * 0.2;
  }

  // Extract hip half-width (yNorm 0.42..0.55 -> bins 2..6).
  let hipHalfWidth = 0;
  for (let b = 2; b <= 6; b += 1) {
    if (bodyContour[b]! > hipHalfWidth) hipHalfWidth = bodyContour[b]!;
  }
  return {
    hipHalfWidth: Math.max(
      anatHeight * 0.095,
      Math.min(maxWidth, hipHalfWidth || anatHeight * 0.115),
    ),
    bodyContour,
  };
}

interface HandExtentStats {
  handTipAlong: number;
  handCenterZ: number;
  handZHalfSpan: number;
}

function measureHandExtent(
  meshes: readonly ArmSegmentationInputMesh[],
  perMeshTags: readonly Int8Array[],
  ray: RawArmRay,
  sideSign: -1 | 1,
  anatHeight: number,
  centerZ: number,
): HandExtentStats {
  if (!ray.valid) {
    return {
      handTipAlong: ray.armLength,
      handCenterZ: centerZ,
      handZHalfSpan: anatHeight * 0.03,
    };
  }
  let maxAlong = ray.armLength;
  const maxAllowedAlong = ray.armLength * 1.3;
  for (let mi = 0; mi < meshes.length; mi += 1) {
    const m = meshes[mi]!;
    if (m.isFace) continue;
    const pos = m.basePositions;
    const tags = perMeshTags[mi]!;
    const isZUp = m.upAxis === 'z';
    for (let i = 0; i < tags.length; i += 1) {
      if (tags[i] !== sideSign) continue;
      const i3 = i * 3;
      const x = pos[i3]!;
      const y = isZUp ? pos[i3 + 2]! : pos[i3 + 1]!;
      const z = isZUp ? -pos[i3 + 1]! : pos[i3 + 2]!;
      const { along } = projectToArm(x, y, z, ray, sideSign);
      if (along > maxAlong && along <= maxAllowedAlong) {
        maxAlong = along;
      }
    }
  }

  const handMinAlong = maxAlong * 0.78;
  let minZ = Infinity;
  let maxZ = -Infinity;
  for (let mi = 0; mi < meshes.length; mi += 1) {
    const m = meshes[mi]!;
    if (m.isFace) continue;
    const pos = m.basePositions;
    const tags = perMeshTags[mi]!;
    const isZUp = m.upAxis === 'z';
    for (let i = 0; i < tags.length; i += 1) {
      if (tags[i] !== sideSign) continue;
      const i3 = i * 3;
      const x = pos[i3]!;
      const y = isZUp ? pos[i3 + 2]! : pos[i3 + 1]!;
      const z = isZUp ? -pos[i3 + 1]! : pos[i3 + 2]!;
      const { along } = projectToArm(x, y, z, ray, sideSign);
      if (along >= handMinAlong) {
        if (z < minZ) minZ = z;
        if (z > maxZ) maxZ = z;
      }
    }
  }

  const handCenterZ = Number.isFinite(minZ) ? (minZ + maxZ) * 0.5 : ray.shoulderZ;
  const handZHalfSpan = Number.isFinite(minZ)
    ? Math.max(anatHeight * 0.018, (maxZ - minZ) * 0.5)
    : anatHeight * 0.03;
  return { handTipAlong: maxAlong, handCenterZ, handZHalfSpan };
}

function finalizeArmPose(
  ray: RawArmRay,
  handStats: HandExtentStats,
  sideSign: -1 | 1,
  minY: number,
  centerX: number,
  centerZ: number,
  anatHeight: number,
  bodyContour: Float32Array,
): ArmSidePose {
  if (!ray.valid) {
    return makeFallbackArm(
      sideSign,
      centerX,
      centerZ,
      ray.shoulderY,
      anatHeight * 0.072,
      anatHeight,
    );
  }
  const fullLen = handStats.handTipAlong;
  const restAngle = Math.atan2(Math.abs(ray.dirX), Math.max(0.01, -ray.dirY));

  // Evaluate rigid 2-joint clearance along the true arm centerline minus sleek bare-arm radius
  // at elbow (0.50), mid-forearm (0.66), wrist (0.80), and knuckles (0.94). Immune to jacket hems
  // and puffy sleeves near the armpit while hugging narrow waists & curvy hips tightly.
  const stations: ReadonlyArray<{ frac: number; skinRadius: number }> = [
    { frac: 0.5, skinRadius: anatHeight * 0.013 },
    { frac: 0.66, skinRadius: anatHeight * 0.013 },
    { frac: 0.8, skinRadius: anatHeight * 0.012 },
    { frac: 0.94, skinRadius: anatHeight * 0.012 },
  ];
  const airCushion = anatHeight * 0.004; // ~0.7cm tight sleek gap outside waist/hip/thigh
  const maxShoulderDrop = Math.max(0, Math.min(restAngle - 0.02, restAngle > 0.95 ? 0.66 : 0.56));

  const rotZ = (
    px: number,
    py: number,
    pivX: number,
    pivY: number,
    angle: number,
  ): [number, number] => {
    const c = Math.cos(angle);
    const s = Math.sin(angle);
    const rx = px - pivX;
    const ry = py - pivY;
    return [pivX + rx * c - ry * s, pivY + rx * s + ry * c];
  };

  const clearsContour = (shDrop: number, elIn: number): boolean => {
    const shZ = -sideSign * shDrop;
    const [ex, ey] = rotZ(
      ray.shoulderX + ray.dirX * fullLen * 0.48,
      ray.shoulderY + ray.dirY * fullLen * 0.48,
      ray.shoulderX,
      ray.shoulderY,
      shZ,
    );
    for (const st of stations) {
      const cx0 = ray.shoulderX + ray.dirX * fullLen * st.frac;
      const cy0 = ray.shoulderY + ray.dirY * fullLen * st.frac;
      let [rx, ry] = rotZ(cx0, cy0, ray.shoulderX, ray.shoulderY, shZ);
      const ew = smoothstep(0.5, 0.76, st.frac);
      if (ew > 1e-4 && Math.abs(elIn) > 1e-4) {
        [rx, ry] = rotZ(rx, ry, ex, ey, -sideSign * elIn * ew);
      }
      const contourX = sampleBodyContour(bodyContour, ry, minY, anatHeight);
      const innerSkinLat = (rx - centerX) * sideSign - st.skinRadius;
      if (innerSkinLat < contourX + airCushion) return false;
    }
    return true;
  };

  // Binary search the tightest rigid shoulder drop angle that clears the waist & hip contour.
  let lo = 0;
  let hi = maxShoulderDrop;
  for (let iter = 0; iter < 14; iter += 1) {
    const mid = (lo + hi) * 0.5;
    if (clearsContour(mid, 0)) lo = mid;
    else hi = mid;
  }
  const shoulderDropAngle = lo;

  // Add natural inward forearm contour drape (0..0.11 rad) below the elbow whenever hip clearance allows.
  let eLo = 0;
  let eHi = Math.min(0.11, Math.max(0, restAngle - shoulderDropAngle));
  for (let iter = 0; iter < 10; iter += 1) {
    const mid = (eLo + eHi) * 0.5;
    if (clearsContour(shoulderDropAngle, mid)) eLo = mid;
    else eHi = mid;
  }
  const elbowInwardAngle = eLo;

  return {
    shoulderX: ray.shoulderX,
    shoulderY: ray.shoulderY,
    shoulderZ: ray.shoulderZ,
    dirX: ray.dirX,
    dirY: ray.dirY,
    dirZ: ray.dirZ,
    armLength: fullLen,
    shoulderDropAngle,
    elbowInwardAngle,
    handCenterZ: handStats.handCenterZ,
    handZHalfSpan: handStats.handZHalfSpan,
  };
}

/**
 * Segments left and right arms globally across all non-face meshes, populates pure 1D axial
 * `armMaskL/R` & `armAlongL/R` arrays (preserving full 360° cross-section volume with zero bicep
 * pinching and zero torso/hip/belt leakage), and returns anatomical shoulder/hip pose parameters.
 */
export function buildGlobalArmSegmentation(
  meshes: readonly ArmSegmentationInputMesh[],
  bounds: {
    minY: number;
    anatHeight: number;
    centerX: number;
    centerZ: number;
    neckY: number;
  },
  cacheRef?: { current: ArmSegmentationCache | null },
): ArmSegmentationResult {
  const { minY, anatHeight, centerX, centerZ, neckY } = bounds;
  // Match real Bip001_UpperArm proportions measured across Genshin/HoYo skeletons:
  // ~5.5% anatHeight below neckY and ~7.2% anatHeight laterally from spine centerline.
  const shoulderY = Math.max(
    minY + anatHeight * 0.71,
    Math.min(minY + anatHeight * 0.82, neckY - anatHeight * 0.058),
  );
  const approxShoulderX = anatHeight * 0.072;

  const leftRay = fitRawArmRay(
    meshes,
    -1,
    minY,
    anatHeight,
    centerX,
    centerZ,
    shoulderY,
    approxShoulderX,
  );
  const rightRay = fitRawArmRay(
    meshes,
    1,
    minY,
    anatHeight,
    centerX,
    centerZ,
    shoulderY,
    approxShoulderX,
  );

  const signature = buildTopologySignature(meshes);
  let perMeshTags: Int8Array[];
  if (cacheRef?.current && cacheRef.current.signature === signature) {
    perMeshTags = cacheRef.current.perMeshTags;
  } else {
    const hasIndices = meshes.some((m) => !m.isFace && Boolean(m.geo.getIndex()));
    if (hasIndices) {
      const bfs = classifyArmVerticesWeldedBfs(
        meshes,
        leftRay,
        rightRay,
        anatHeight,
        centerX,
        shoulderY,
        approxShoulderX,
      );
      perMeshTags = bfs.perMeshTags;
      if (cacheRef) {
        cacheRef.current = {
          signature,
          perMeshTags: bfs.perMeshTags,
          vertToNode: bfs.vertToNode,
          nodeCount: bfs.nodeCount,
          offsets: bfs.offsets,
          adj: bfs.adj,
        };
      }
    } else {
      perMeshTags = classifyArmVerticesFallback(
        meshes,
        leftRay,
        rightRay,
        anatHeight,
        centerX,
        shoulderY,
        approxShoulderX,
      );
      if (cacheRef) {
        cacheRef.current = {
          signature,
          perMeshTags,
          vertToNode: [],
          nodeCount: 0,
          offsets: new Uint32Array(0),
          adj: new Int32Array(0),
        };
      }
    }
  }

  const { hipHalfWidth, bodyContour } = measureNonArmBodyContour(
    meshes,
    perMeshTags,
    minY,
    anatHeight,
    centerX,
    centerZ,
  );

  const leftHandStats = measureHandExtent(meshes, perMeshTags, leftRay, -1, anatHeight, centerZ);
  const rightHandStats = measureHandExtent(meshes, perMeshTags, rightRay, 1, anatHeight, centerZ);

  const leftArm = finalizeArmPose(
    leftRay,
    leftHandStats,
    -1,
    minY,
    centerX,
    centerZ,
    anatHeight,
    bodyContour,
  );
  const rightArm = finalizeArmPose(
    rightRay,
    rightHandStats,
    1,
    minY,
    centerX,
    centerZ,
    anatHeight,
    bodyContour,
  );

  // Assign pure 1D axial bone weights starting right at the true shoulder joint (deltoid/armpit)
  // so the full upper arm rotates straight & volume-preserving with zero mid-bicep bend.
  // Normalize armAlong against true fingertip extent (`handTipAlong`) so wrist (0.78), MCP (0.87),
  // PIP (0.935), and fingertips (1.00) align identically across every character & game.
  const axialStart = -anatHeight * 0.008;
  const axialFull = anatHeight * 0.056;
  const fabricOuterStart = anatHeight * 0.056;
  const fabricOuterEnd = anatHeight * 0.074;

  for (let mi = 0; mi < meshes.length; mi += 1) {
    const m = meshes[mi]!;
    m.armMaskL.fill(0);
    m.armMaskR.fill(0);
    m.armAlongL.fill(0);
    m.armAlongR.fill(0);
    if (m.isFace) continue;

    const pos = m.basePositions;
    const tags = perMeshTags[mi]!;
    const isZUp = m.upAxis === 'z';
    for (let i = 0; i < tags.length; i += 1) {
      const tag = tags[i]!;
      if (tag === 0) continue;
      const i3 = i * 3;
      const x = pos[i3]!;
      const y = isZUp ? pos[i3 + 2]! : pos[i3 + 1]!;
      const z = isZUp ? -pos[i3 + 1]! : pos[i3 + 2]!;
      const sideSign: -1 | 1 = tag < 0 ? -1 : 1;
      const ray = sideSign < 0 ? leftRay : rightRay;
      const fullLen = sideSign < 0 ? leftHandStats.handTipAlong : rightHandStats.handTipAlong;
      const { along, perpXY } = projectToArm(x, y, z, ray, sideSign);
      const axialW = smoothstep(axialStart, axialFull, along);
      // Only taper loose hanging sleeve wings far outside real arm skin radius (> 5.6% anatHeight).
      const fabricTaper = 1 - smoothstep(fabricOuterStart, fabricOuterEnd, perpXY);
      const w = axialW * fabricTaper;
      const alongFrac = Math.max(0, Math.min(1.02, along / Math.max(fullLen, 0.01)));
      if (tag < 0) {
        m.armMaskL[i] = w;
        m.armAlongL[i] = alongFrac;
      } else {
        m.armMaskR[i] = w;
        m.armAlongR[i] = alongFrac;
      }
    }
  }

  return {
    shoulderY,
    shoulderOffsetX: approxShoulderX,
    hipHalfWidth,
    bodyContour,
    leftArm,
    rightArm,
  };
}
