import { describe, expect, it } from 'vitest';
import * as THREE from 'three';
import { createTemplateFaceSource, placeFaceMeshes, type FaceSource } from './facePlacement';
import type { HeadAnchorLike } from './headFrame';
import { computeCanonicalAabb } from './meshMath';
import type { ParsedMeshInput } from './webGpuEngineTypes';

function makeMesh(id: string, positions: Float32Array): ParsedMeshInput {
  const vCount = Math.floor(positions.length / 3);
  const indices = new Uint32Array(Math.max(3, vCount));
  for (let i = 0; i < indices.length; i += 1) indices[i] = i % Math.max(1, vCount);
  return { id, label: id, positions, normals: null, uvs: null, indices };
}

function makeSyntheticFbxSource(neckY: number, mirrorAsymX = 0.06): FaceSource {
  const facePos = new Float32Array([
    -0.065,
    neckY + 0.04,
    0.04,
    0.065,
    neckY + 0.04,
    0.04,
    0.0,
    neckY + 0.24,
    0.06,
    0.0,
    neckY + 0.14,
    -0.02,
  ]);
  const probePts: Array<[number, number, number]> = [];
  for (let i = 0; i < 20; i += 1) {
    probePts.push([mirrorAsymX + i * 0.004, neckY + 0.08 + (i % 4) * 0.04, 0.07]);
  }
  const mesh = makeMesh('fbx-face-fill-test-0', facePos);
  const faceBounds = computeCanonicalAabb([mesh], 'y')!;
  return {
    kind: 'fbx',
    meshes: [mesh],
    rigAnchor: {
      neckPos: [0, neckY, 0],
      headPos: [0, neckY + 0.08, 0.01],
      footY: 0,
      clavicleSpan: 0.16,
      faceBounds,
      mirrorProbePoints: probePts,
      hasSkeletonBones: true,
    },
  };
}

function makeBipedPositions(
  shoulderY: number,
  neckY: number,
  headTopY: number,
  earTopY?: number,
): Float32Array {
  const pts: number[] = [];
  for (let i = 0; i < 20; i += 1) {
    const y = (i / 19) * (shoulderY - 0.1);
    pts.push(-0.08, y, 0.02, 0.08, y, 0.02);
  }
  for (let i = 0; i < 16; i += 1) {
    const x = -0.16 + (i / 15) * 0.32;
    pts.push(x, shoulderY, 0, x, shoulderY - 0.03, 0);
  }
  for (let i = 0; i < 16; i += 1) {
    const ang = (i / 16) * Math.PI * 2;
    pts.push(Math.cos(ang) * 0.042, neckY, Math.sin(ang) * 0.042);
  }
  for (let k = 0; k < 5; k += 1) {
    const y = neckY + 0.04 + (k / 4) * (headTopY - neckY - 0.04);
    for (let i = 0; i < 12; i += 1) {
      const ang = (i / 12) * Math.PI * 2;
      pts.push(Math.cos(ang) * 0.095, y, Math.sin(ang) * 0.095);
    }
  }
  if (earTopY) {
    for (let k = 0; k < 8; k += 1) {
      const y = headTopY + (k / 7) * (earTopY - headTopY);
      pts.push(-0.04, y, 0, 0.04, y, 0);
    }
  }
  return new Float32Array(pts);
}

describe('facePlacement (unified skeleton-first FacePlacer deep module)', () => {
  it('snaps matched-archetype FBX 1:1 (offset=0, scale=1) with X-mirror winding flip and hat immunity', () => {
    const source = makeSyntheticFbxSource(1.254, 0.05);
    const modPts: number[] = [0, 0, 0, 0, 1.92, 0]; // tall 1.92m hat!
    for (let i = 0; i < 20; i += 1) {
      modPts.push(-(0.05 + i * 0.004), 1.254 + 0.08 + (i % 4) * 0.04, 0.07);
    }
    const anchor: HeadAnchorLike = {
      // Rust HeadAnchor.neck_center[1] sits at the anatomical neck-to-face collar rim (~1.294m on Girl rigs)
      neck_center: [0, 1.294, -0.006],
      neck_radius: 0.045,
      head_center: [0, 1.33, 0.004],
      crown_y: 1.51,
      face_width_w: 0.145,
      has_built_in_face: false,
      source: 'blend_bone',
      confidence: 0.96,
    };
    const placed = placeFaceMeshes(
      source,
      anchor,
      [{ id: 'body', positions: new Float32Array(modPts) }],
      'y',
      THREE,
    );
    expect(placed.appliedTransform.scale).toBeCloseTo(1, 5);
    expect(placed.appliedTransform.flipX).toBe(true);
    expect(placed.appliedTransform.offset[1]).toBeCloseTo(0, 5);
    // Triangle winding flipped when mirrored: [0,1,2] -> [0,2,1]
    expect(placed.meshes[0]!.indices[1]).toBe(2);
    expect(placed.meshes[0]!.indices[2]).toBe(1);
  });

  it('aligns Girl FBX cleanly onto Tall Lady mod with bunny ears via HeadAnchor and fallback', () => {
    const girlSource = makeSyntheticFbxSource(1.254);
    const ladyBody = makeBipedPositions(1.41, 1.45, 1.7, 1.94);

    // With Rust HeadAnchor
    const ladyAnchor: HeadAnchorLike = {
      neck_center: [0, 1.44, -0.005],
      neck_radius: 0.048,
      head_center: [0, 1.52, 0.002],
      crown_y: 1.7,
      face_width_w: 0.152,
      has_built_in_face: false,
      source: 'blend_bone',
      confidence: 0.94,
    };
    const withAnchor = placeFaceMeshes(
      girlSource,
      ladyAnchor,
      [{ id: 'body', positions: ladyBody }],
      'y',
      THREE,
    );
    expect(withAnchor.placedFaceBounds.minY).toBeGreaterThan(1.43);
    expect(withAnchor.placedFaceBounds.maxY).toBeLessThanOrEqual(1.71);
    expect(withAnchor.appliedTransform.scale).toBeLessThan(1.15);

    // Without HeadAnchor (fallback silhouette)
    const fallback = placeFaceMeshes(
      girlSource,
      null,
      [{ id: 'body', positions: ladyBody }],
      'y',
      THREE,
    );
    expect(Math.abs(fallback.placedFaceBounds.minY - 1.49)).toBeLessThan(0.05);
    expect(fallback.appliedTransform.scale).toBeLessThan(1.15);
  });

  it('aligns Z-up template faces onto headless bodies, floating hair caps, rear-tail mods, and haired cavities without mutating inputs', () => {
    const templateFace = new Float32Array([
      -0.07, -0.075, 1.325, 0.07, -0.075, 1.325, 0.0, 0.008, 1.42, 0.0, -0.06, 1.524,
    ]);
    const origCopy = new Float32Array(templateFace);
    const templateMesh = makeMesh('baseasset-zzmi-template-0', templateFace);
    const templateSource = createTemplateFaceSource([templateMesh], 'z')!;
    expect(templateSource).not.toBeNull();

    // 1. Headless tall body in Z-up: feet Z=0, shoulders Z=1.36, neck Z=1.44
    const bodyPts: number[] = [];
    for (let i = 0; i < 40; i += 1) {
      const z = (i / 39) * 1.44;
      const halfW = z > 1.38 ? 0.045 : z > 1.28 ? 0.17 : 0.1;
      bodyPts.push(-halfW, 0, z, halfW, 0, z);
    }
    const headless = placeFaceMeshes(
      templateSource,
      null,
      [{ id: 'body', positions: new Float32Array(bodyPts) }],
      'z',
      THREE,
    );
    expect(Array.from(templateFace)).toEqual(Array.from(origCopy));
    expect(Math.abs(headless.placedFaceBounds.minY - 1.428)).toBeLessThan(0.02);

    // 2. Lateral weapon (Corin chainsaw at x=-0.38, Z=2.05) must NOT pull face upward
    const withWeapon = [...bodyPts];
    for (let i = 0; i < 30; i += 1) withWeapon.push(-0.38, 0, 0.8 + (i / 29) * 1.25);
    const weaponRes = placeFaceMeshes(
      templateSource,
      null,
      [{ id: 'body', positions: new Float32Array(withWeapon) }],
      'z',
      THREE,
    );
    expect(weaponRes.placedFaceBounds.maxY).toBeLessThan(1.7);

    // 3. Ellen-like floating hair cap (Z=1.42..1.58 above torso gap)
    const ellenPts: number[] = [];
    for (let i = 0; i < 30; i += 1) {
      const z = (i / 29) * 1.12;
      ellenPts.push(-0.08, -0.04, z, 0.08, -0.04, z);
    }
    for (let i = 0; i < 30; i += 1) {
      const z = 1.42 + (i / 29) * 0.16;
      ellenPts.push(-0.06, -0.07, z, 0.06, -0.07, z, 0, 0.02, z);
    }
    const ellenRes = placeFaceMeshes(
      templateSource,
      null,
      [{ id: 'body', positions: new Float32Array(ellenPts) }],
      'z',
      THREE,
    );
    expect(ellenRes.placedFaceBounds.maxY).toBeGreaterThan(1.48);
    expect(ellenRes.placedFaceBounds.maxY).toBeLessThan(1.62);

    // 4. Nekomata rear cat tails (Z up to 1.38 at rear Y=+0.55) must NOT pull face above 1.12m neck
    const nekoPts: number[] = [];
    for (let i = 0; i < 40; i += 1) {
      const z = (i / 39) * 1.12;
      const halfW = z > 1.07 ? 0.042 : z > 0.98 ? 0.15 : 0.09;
      nekoPts.push(-halfW, 0, z, halfW, 0, z);
    }
    for (let i = 0; i < 30; i += 1) {
      const z = 0.7 + (i / 29) * 0.68;
      nekoPts.push(0, 0.55, z, 0.02, 0.5, z);
    }
    const nekoRes = placeFaceMeshes(
      templateSource,
      null,
      [{ id: 'body', positions: new Float32Array(nekoPts) }],
      'z',
      THREE,
    );
    expect(Math.abs(nekoRes.placedFaceBounds.minY - 1.108)).toBeLessThan(0.03);

    // 5. Lucy curvy headless body + below-floor props at Z=-0.49
    const lucyPts: number[] = [];
    for (let i = 0; i < 60; i += 1) {
      const z = (i / 59) * 1.16;
      let halfW = 0.11;
      let frontY = -0.05;
      if (z >= 0.7 && z <= 0.8) {
        halfW = 0.13;
        frontY = -0.114;
      } else if (z > 0.8 && z <= 0.88) {
        halfW = 0.09;
        frontY = -0.07;
      } else if (z > 0.88 && z <= 1.04) {
        halfW = 0.19;
        frontY = -0.124;
      } else if (z > 1.11) {
        halfW = 0.032;
        frontY = -0.005;
      }
      lucyPts.push(-halfW, 0, z, halfW, 0, z, -0.03, frontY, z, 0, frontY, z, 0.03, frontY, z);
    }
    for (let i = 0; i < 16; i += 1) lucyPts.push(0, 0, -0.49);
    const lucyRes = placeFaceMeshes(
      templateSource,
      null,
      [{ id: 'body', positions: new Float32Array(lucyPts) }],
      'z',
      THREE,
    );
    expect(Math.abs(lucyRes.placedFaceBounds.minY - 1.148)).toBeLessThan(0.035);

    // 6. Anby haired cavity: face maxZ stays forward (> +0.055) of back hair wall
    const anbyPts: number[] = [];
    for (let i = 0; i < 30; i += 1) {
      const z = (i / 29) * 1.24;
      anbyPts.push(-0.1, -0.02, z, 0.1, -0.02, z, 0, -0.08, z);
    }
    for (let i = 0; i < 30; i += 1) {
      const z = 1.28 + (i / 29) * 0.27;
      anbyPts.push(-0.08, 0.09, z, 0.08, 0.09, z, -0.03, -0.085, z, 0.03, -0.085, z);
    }
    const anbyRes = placeFaceMeshes(
      templateSource,
      null,
      [{ id: 'body', positions: new Float32Array(anbyPts) }],
      'z',
      THREE,
    );
    expect(anbyRes.placedFaceBounds.maxZ).toBeGreaterThan(0.055);
  });

  it('locks Barbara (1.269m) & Aloy (1.252m) Girl FBX faces 1:1 with zero vertical drop, lifts Anby (+2.4cm), and places EFMI templates', () => {
    const girlSource = makeSyntheticFbxSource(1.254, 0.05);
    const girlBody = makeBipedPositions(1.21, 1.26, 1.5);

    for (const neckY of [1.269, 1.252]) {
      const anchor: HeadAnchorLike = {
        neck_center: [0, neckY, -0.005],
        neck_radius: 0.044,
        head_center: [0, 1.334, 0.005],
        crown_y: 1.5,
        face_width_w: 0.145,
        has_built_in_face: false,
        source: 'blend_bone',
        confidence: 0.94,
      };
      const placed = placeFaceMeshes(
        girlSource,
        anchor,
        [{ id: 'body', positions: girlBody }],
        'y',
        THREE,
      );
      expect(placed.appliedTransform.scale).toBeCloseTo(1, 5);
      expect(placed.appliedTransform.offset[1]).toBeCloseTo(0, 5);
      expect(placed.placedFaceBounds.minY).toBeCloseTo(girlSource.rigAnchor.faceBounds.minY, 4);
    }

    // Anby haired template (`neckY=1.295, crownY=1.559`): eyes stay raised behind visor (`minY >= 1.315`)
    const templateFace = new Float32Array([
      -0.07, -0.075, 1.325, 0.07, -0.075, 1.325, 0.0, 0.008, 1.42, 0.0, -0.06, 1.524,
    ]);
    const zzmiSource = createTemplateFaceSource(
      [makeMesh('baseasset-zzmi-template-0', templateFace)],
      'z',
    )!;
    const anbyAnchor: HeadAnchorLike = {
      neck_center: [0, 1.295, -0.01],
      neck_radius: 0.045,
      head_center: [0, 1.42, 0.005],
      crown_y: 1.559,
      face_width_w: 0.148,
      has_built_in_face: false,
      source: 'blend_bone',
      confidence: 0.96,
    };
    const anbyBodyPts: number[] = [];
    for (let i = 0; i < 40; i += 1) {
      const z = 1.29 + (i / 39) * 0.27;
      anbyBodyPts.push(-0.08, 0.08, z, 0.08, 0.08, z, 0, -0.088, z);
    }
    const anbyPlaced = placeFaceMeshes(
      zzmiSource,
      anbyAnchor,
      [{ id: 'hair', positions: new Float32Array(anbyBodyPts) }],
      'z',
      THREE,
    );
    expect(anbyPlaced.placedFaceBounds.minY).toBeGreaterThanOrEqual(1.314);

    // EFMI template face (`Perlica Component1` style, `Y=1.427..1.628`) onto Ardelia (`neckY=1.434`)
    const efmiFace = new Float32Array([
      -0.07, -0.08, 1.427, 0.07, -0.08, 1.427, 0.0, 0.02, 1.52, 0.0, -0.05, 1.628,
    ]);
    const efmiSource = createTemplateFaceSource(
      [makeMesh('baseasset-efmi-template-0-face', efmiFace)],
      'z',
    )!;
    const ardeliaAnchor: HeadAnchorLike = {
      neck_center: [0, 1.434, -0.005],
      neck_radius: 0.046,
      head_center: [0, 1.53, 0.01],
      crown_y: 1.69,
      face_width_w: 0.15,
      has_built_in_face: false,
      source: 'blend_bone',
      confidence: 0.9,
    };
    const efmiPlaced = placeFaceMeshes(
      efmiSource,
      ardeliaAnchor,
      [{ id: 'body', positions: new Float32Array([0, 0, 0, 0, 0, 1.68]) }],
      'z',
      THREE,
    );
    expect(efmiPlaced.placedFaceBounds.minY).toBeGreaterThan(1.42);
    expect(efmiPlaced.placedFaceBounds.minY).toBeLessThan(1.46);
  });
});
