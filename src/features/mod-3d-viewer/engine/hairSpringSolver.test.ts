import { describe, expect, it } from 'vitest';
import { estimateHeadFrame } from './headFrame';
import {
  applyHairSpringToMeshPositions,
  buildHairSpringSimulation,
  computeHairDualSegmentWeight,
  computeHeadTurnYawRad,
  resetHairSpringSimulation,
  stepHairSpring,
  type HairSpringInputMesh,
} from './hairSpringSolver';
import type { Bounds3 } from './meshMath';

function createLongBackHairFixture(): {
  meshes: HairSpringInputMesh[];
  headFrame: ReturnType<typeof estimateHeadFrame>;
  neckY: number;
  bounds: Bounds3;
} {
  const neckY = 1.25;
  const headFrame = estimateHeadFrame({
    neckY,
    centerX: 0,
    centerZ: 0,
    cavityWidthX: 0.145,
    crownY: 1.48,
  });

  // Trailing ponytail/back hair curtain strictly behind the skull (z = -0.09..-0.13)
  // extending from crown down past neck to y = 1.00.
  const hairCoords: number[] = [];
  const rows = 10;
  for (let r = 0; r < rows; r += 1) {
    const t = r / (rows - 1);
    const y = 1.44 - t * 0.44;
    const z = -0.095 - t * 0.04;
    hairCoords.push(-0.02, y, z, 0.0, y, z, 0.02, y, z);
  }
  // Include a couple of root verts right inside the skull sphere collider edge to exercise
  // the rigid leading-run anti-pop guard.
  hairCoords.push(0.0, 1.45, -0.055, 0.01, 1.45, -0.055);

  // Add side-left hair strand as well so multiple sectors form.
  for (let r = 0; r < 6; r += 1) {
    const t = r / 5;
    const y = 1.42 - t * 0.25;
    hairCoords.push(-0.11, y, -0.04, -0.1, y, -0.06);
  }

  // Front face mesh that MUST NEVER be bound to spring chains.
  const faceCoords = new Float32Array([
    -0.04, 1.32, 0.06, 0.04, 1.32, 0.06, -0.04, 1.43, 0.065, 0.04, 1.43, 0.065, 0.0, 1.36, -0.09,
    0.0, 1.1, -0.12,
  ]);

  const meshes: HairSpringInputMesh[] = [
    {
      id: 'CharacterHairBack',
      positions: new Float32Array(hairCoords),
      isFace: false,
      upAxis: 'y',
      isHairHint: true,
    },
    {
      id: 'CharacterFace',
      positions: faceCoords,
      isFace: true,
      upAxis: 'y',
    },
  ];

  const bounds: Bounds3 = {
    minX: -0.3,
    maxX: 0.3,
    minY: 0,
    maxY: 1.6,
    minZ: -0.25,
    maxZ: 0.2,
    height: 1.6,
  };

  return { meshes, headFrame, neckY, bounds };
}

function maxVertexDisplacement(a: Float32Array, b: Float32Array): number {
  let maxD = 0;
  for (let i = 0; i < a.length; i += 3) {
    const d = Math.hypot(a[i]! - b[i]!, a[i + 1]! - b[i + 1]!, a[i + 2]! - b[i + 2]!);
    if (d > maxD) maxD = d;
  }
  return maxD;
}

describe('hairSpringSolver (Verlet hair physics, collider & dual-segment blend)', () => {
  it('computes the 3.0s HairDeck smoothstep head-turn yaw sweep (+45 -> -45 -> 0)', () => {
    expect(computeHeadTurnYawRad(0)).toBe(0);
    expect(computeHeadTurnYawRad(0.15)).toBe(0);
    expect(computeHeadTurnYawRad(0.7)).toBeCloseTo(Math.PI / 4, 5);
    expect(computeHeadTurnYawRad(1.8)).toBeCloseTo(-Math.PI / 4, 5);
    expect(computeHeadTurnYawRad(2.65)).toBe(0);
    expect(computeHeadTurnYawRad(3.0)).toBe(0);
  });

  it('produces exact 0.0 displacement on frame 0 rest and after resetHairSpringSimulation', () => {
    const { meshes, headFrame, neckY, bounds } = createLongBackHairFixture();
    const sim = buildHairSpringSimulation(meshes, headFrame, neckY, bounds);
    expect(sim.chains.length).toBeGreaterThanOrEqual(2);
    expect(sim.bindings.length).toBeGreaterThanOrEqual(1);

    const out = new Float32Array(meshes[0]!.positions.length);
    applyHairSpringToMeshPositions(sim, 0, meshes[0]!.positions, out, 'y', 1);
    expect(maxVertexDisplacement(meshes[0]!.positions, out)).toBe(0);

    // Perturb with head turn, then reset and confirm exact 0.0 restoration.
    for (let i = 0; i < 20; i += 1) {
      stepHairSpring(sim, 1 / 60, computeHeadTurnYawRad(0.2 + i / 60), 0, 0, 0);
    }
    resetHairSpringSimulation(sim);
    applyHairSpringToMeshPositions(sim, 0, meshes[0]!.positions, out, 'y', 1);
    expect(maxVertexDisplacement(meshes[0]!.positions, out)).toBe(0);
  });

  it('lags trailing hair smoothly during head yaw and settles cleanly back to rest', () => {
    const { meshes, headFrame, neckY, bounds } = createLongBackHairFixture();
    const sim = buildHairSpringSimulation(meshes, headFrame, neckY, bounds);
    const base = meshes[0]!.positions;
    const out = new Float32Array(base.length);

    let peakTurnDisp = 0;
    const dt = 1 / 60;
    for (let frame = 0; frame < 180; frame += 1) {
      const t = frame * dt;
      const yaw = computeHeadTurnYawRad(t);
      stepHairSpring(sim, dt, yaw, 0, 0, 0);
      applyHairSpringToMeshPositions(sim, 0, base, out, 'y', 1);
      const disp = maxVertexDisplacement(base, out);
      expect(Number.isFinite(disp)).toBe(true);
      expect(disp).toBeLessThanOrEqual(sim.maxDisplacement + 1e-5);
      if (t >= 0.2 && t <= 1.7) {
        peakTurnDisp = Math.max(peakTurnDisp, disp);
      }
    }
    expect(peakTurnDisp).toBeGreaterThan(0.002);

    // Settle for 2.5 seconds at yaw = 0 with zero gravity to confirm clean convergence.
    for (let frame = 0; frame < 150; frame += 1) {
      stepHairSpring(sim, dt, 0, 0, 0, 0, 0.4, 42, 0);
    }
    applyHairSpringToMeshPositions(sim, 0, base, out, 'y', 1);
    const settledDisp = maxVertexDisplacement(base, out);
    expect(settledDisp).toBeLessThan(peakTurnDisp * 0.35);
  });

  it('keeps non-leading-run joints strictly outside skull sphere collider and finite', () => {
    const { meshes, headFrame, neckY, bounds } = createLongBackHairFixture();
    const sim = buildHairSpringSimulation(meshes, headFrame, neckY, bounds);
    const dt = 1 / 60;

    for (let frame = 0; frame < 120; frame += 1) {
      const yaw = computeHeadTurnYawRad((frame * dt) % 3);
      const pitch = Math.sin(frame * 0.15) * 0.25;
      const offX = Math.sin(frame * 0.2) * 0.03;
      const offY = Math.cos(frame * 0.2) * 0.02;
      stepHairSpring(sim, dt, yaw, pitch, offX, offY, 0.35, 50, 0.35);

      const cx = sim.skullSphereCenter[0] + offX;
      const cy = sim.skullSphereCenter[1] + offY;
      const cz = sim.skullSphereCenter[2];

      for (const chain of sim.chains) {
        const minR = sim.skullSphereRadius + chain.jointRadius;
        for (let j = chain.rigidLeadingCount; j < chain.jointCount; j += 1) {
          const px = chain.currPositions[j * 3]!;
          const py = chain.currPositions[j * 3 + 1]!;
          const pz = chain.currPositions[j * 3 + 2]!;
          expect(Number.isFinite(px) && Number.isFinite(py) && Number.isFinite(pz)).toBe(true);
          const dist = Math.hypot(px - cx, py - cy, pz - cz);
          expect(dist).toBeGreaterThanOrEqual(minR - 1e-5);
        }
      }
    }
  });

  it('preserves C0 continuity of dual-segment skin_blend weights across middle joints', () => {
    const leftSide = computeHairDualSegmentWeight(1, 0.9999, 4);
    const rightSide = computeHairDualSegmentWeight(2, 0.0001, 4);
    // At joint 2, segment 1 weight approaches 0.5 and segment 2 weight approaches 0.5 from both sides.
    expect(leftSide.segA).toBe(1);
    expect(leftSide.segB).toBe(2);
    expect(rightSide.segA).toBe(2);
    expect(rightSide.segB).toBe(1);
    expect(leftSide.alphaA).toBeCloseTo(rightSide.alphaB, 3);
    expect(leftSide.alphaB).toBeCloseTo(rightSide.alphaA, 3);
    expect(leftSide.alphaA).toBeCloseTo(0.5, 3);
    expect(rightSide.alphaA).toBeCloseTo(0.5, 3);
  });

  it('never binds vertices belonging to isFace meshes', () => {
    const { meshes, headFrame, neckY, bounds } = createLongBackHairFixture();
    const sim = buildHairSpringSimulation(meshes, headFrame, neckY, bounds);
    expect(sim.bindings.some((b) => b.meshIndex === 1)).toBe(false);

    const outFace = new Float32Array(meshes[1]!.positions.length);
    applyHairSpringToMeshPositions(sim, 1, meshes[1]!.positions, outFace, 'y', 1);
    expect(maxVertexDisplacement(meshes[1]!.positions, outFace)).toBe(0);
  });
});
