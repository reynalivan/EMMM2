import * as THREE from 'three';
import { describe, expect, it } from 'vitest';
import {
  computeBvhFaceRefinement,
  probeHairCavityWithBvh,
  type HeadMeshLike,
} from './faceNestingBvh';
import type { Bounds3 } from './meshMath';

function quadMesh(
  id: string,
  quads: ReadonlyArray<
    readonly [
      readonly [number, number, number],
      readonly [number, number, number],
      readonly [number, number, number],
      readonly [number, number, number],
    ]
  >,
): HeadMeshLike {
  const pos: number[] = [];
  const idx: number[] = [];
  let base = 0;
  for (const [a, b, c, d] of quads) {
    pos.push(...a, ...b, ...c, ...d);
    idx.push(base, base + 1, base + 2, base, base + 2, base + 3);
    base += 4;
  }
  return {
    id,
    positions: new Float32Array(pos),
    indices: new Uint32Array(idx),
  };
}

describe('faceNestingBvh (three-mesh-bvh front-bangs & hair-cavity nesting)', () => {
  it('measures crown ceiling, front bangs, back hair wall, and temple width accurately', () => {
    const neckY = 1.25;
    // Build a realistic hair cavity around X=0, Y=1.25..1.47, Z=-0.06..+0.075 plus tall bunny ears at Y=1.70
    const hairMesh = quadMesh('HeadHair', [
      // Crown dome cap at Y = 1.47
      [
        [-0.08, 1.47, -0.06],
        [0.08, 1.47, -0.06],
        [0.08, 1.47, 0.08],
        [-0.08, 1.47, 0.08],
      ],
      // Front bangs curtain at Z = +0.075
      [
        [-0.07, 1.35, 0.075],
        [0.07, 1.35, 0.075],
        [0.07, 1.47, 0.075],
        [-0.07, 1.47, 0.075],
      ],
      // Back skull hair wall at Z = -0.055
      [
        [-0.08, 1.25, -0.055],
        [0.08, 1.25, -0.055],
        [0.08, 1.47, -0.055],
        [-0.08, 1.47, -0.055],
      ],
      // Left & right side-hair temple curtains at X = ±0.072
      [
        [-0.072, 1.28, -0.05],
        [-0.072, 1.28, 0.07],
        [-0.072, 1.47, 0.07],
        [-0.072, 1.47, -0.05],
      ],
      [
        [0.072, 1.28, -0.05],
        [0.072, 1.28, 0.07],
        [0.072, 1.47, 0.07],
        [0.072, 1.47, -0.05],
      ],
      // Tall lateral bunny ear at X = +0.08, Y = 1.72 (must NOT pull crownY up!)
      [
        [0.06, 1.5, 0.0],
        [0.11, 1.5, 0.0],
        [0.11, 1.72, 0.0],
        [0.06, 1.72, 0.0],
      ],
    ]);

    const probe = probeHairCavityWithBvh([hairMesh], 'y', neckY, 0, 0, 1.72, THREE);
    expect(probe).not.toBeNull();
    expect(probe!.crownY).toBeCloseTo(1.47, 2);
    expect(probe!.bangsFrontZ).toBeCloseTo(0.075, 2);
    expect(probe!.backSkullZ).toBeCloseTo(-0.055, 2);
    expect(probe!.cavityWidthX).toBeCloseTo(0.144, 2);
  });

  it('recesses a protruding bald forehead behind bangs and shrinks oversized skull width (Zibai fix)', () => {
    const neckY = 1.25;
    const protrudingFace: Bounds3 = {
      minX: -0.085,
      maxX: 0.085, // 17cm wide > 14.4cm hair cavity
      minY: 1.28,
      maxY: 1.5, // 3cm above 1.47m hair crown!
      minZ: -0.02,
      maxZ: 0.095, // 2cm in front of 0.075m bangs!
      height: 0.22,
    };
    const refinement = computeBvhFaceRefinement(protrudingFace, neckY, 0, {
      crownY: 1.47,
      bangsFrontZ: 0.075,
      backSkullZ: -0.055,
      cavityWidthX: 0.144,
      rayHits: 12,
    });
    expect(refinement.extraScale).toBeLessThan(0.92);
    expect(refinement.deltaY).toBeLessThan(-0.01);
    expect(refinement.deltaZ).toBeLessThan(-0.015);
  });

  it('lifts a face that sits too low beneath the neck rim (Barbara fix)', () => {
    const neckY = 1.25;
    const lowFace: Bounds3 = {
      minX: -0.06,
      maxX: 0.06,
      minY: 1.2, // 5cm below neck!
      maxY: 1.4,
      minZ: -0.02,
      maxZ: 0.068,
      height: 0.2,
    };
    const refinement = computeBvhFaceRefinement(lowFace, neckY, 0, {
      crownY: 1.47,
      bangsFrontZ: 0.075,
      backSkullZ: -0.055,
      cavityWidthX: 0.14,
      rayHits: 10,
    });
    expect(refinement.deltaY).toBeGreaterThan(0.025);
    expect(lowFace.maxY + refinement.deltaY).toBeLessThanOrEqual(1.47 - 0.007);
  });

  it('prevents a recessed face from sinking behind the back hair shell (Anby fix)', () => {
    const neckY = 1.25;
    const sunkenFace: Bounds3 = {
      minX: -0.06,
      maxX: 0.06,
      minY: 1.26,
      maxY: 1.45,
      minZ: -0.08,
      maxZ: 0.01, // sunk behind mid-head!
      height: 0.19,
    };
    const refinement = computeBvhFaceRefinement(sunkenFace, neckY, 0, {
      crownY: 1.47,
      bangsFrontZ: null,
      backSkullZ: -0.05,
      cavityWidthX: 0.14,
      rayHits: 8,
    });
    expect(refinement.deltaZ).toBeGreaterThan(0.025);
  });

  it('picks the highest crown ceiling across unsorted multi-layer hair rays', () => {
    // Lower inner-bangs layer listed BEFORE higher outer-crown dome (unsorted BVH hit order),
    // plus side hair walls so BVH meets the >=8-triangle threshold.
    const layeredHair = quadMesh('HeadHairLayered', [
      [
        [-0.08, 1.4, -0.05],
        [0.08, 1.4, -0.05],
        [0.08, 1.4, 0.05],
        [-0.08, 1.4, 0.05],
      ],
      [
        [-0.08, 1.47, -0.05],
        [0.08, 1.47, -0.05],
        [0.08, 1.47, 0.05],
        [-0.08, 1.47, 0.05],
      ],
      [
        [-0.075, 1.28, -0.05],
        [-0.075, 1.28, 0.05],
        [-0.075, 1.47, 0.05],
        [-0.075, 1.47, -0.05],
      ],
      [
        [0.075, 1.28, -0.05],
        [0.075, 1.28, 0.05],
        [0.075, 1.47, 0.05],
        [0.075, 1.47, -0.05],
      ],
    ]);
    const probe = probeHairCavityWithBvh([layeredHair], 'y', 1.25, 0, 0, 1.5, THREE);
    expect(probe).not.toBeNull();
    expect(probe!.crownY).toBeCloseTo(1.47, 2);
  });
});
