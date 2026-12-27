import { describe, expect, it, vi } from 'vitest';
import * as THREE from 'three';
import * as armSegmentation from './armSegmentation';
import { createMotionController } from './motionController';

function makeBipedGeometry(upAxis: 'y' | 'z') {
  // Vertices in canonical Y-Up space:
  // 0: feet (-0.08, 0.0, 0.0)
  // 1: head (0.0, 1.6, 0.0)
  // 2: chest L (-0.08, 1.15, 0.09)
  // 3: chest R (0.08, 1.15, 0.09)
  // 4: arm L (-0.30, 1.15, 0.0)
  // 5: back (0.0, 1.15, -0.09)
  // 6: foot L (-0.08, 0.1, 0.0)
  // 7: foot R (0.08, 0.1, 0.0)
  const canonical: Array<[number, number, number]> = [
    [-0.08, 0.0, 0.0],
    [0.0, 1.6, 0.0],
    [-0.08, 1.15, 0.09],
    [0.08, 1.15, 0.09],
    [-0.3, 1.15, 0.0],
    [0.0, 1.15, -0.09],
    [-0.08, 0.1, 0.0],
    [0.08, 0.1, 0.0],
    [0.3, 1.15, 0.0],
  ];
  const raw = new Float32Array(canonical.length * 3);
  canonical.forEach(([x, y, z], i) => {
    if (upAxis === 'z') {
      raw[i * 3] = x;
      raw[i * 3 + 1] = -z;
      raw[i * 3 + 2] = y;
    } else {
      raw[i * 3] = x;
      raw[i * 3 + 1] = y;
      raw[i * 3 + 2] = z;
    }
  });
  const geo = new THREE.BufferGeometry();
  geo.setAttribute('position', new THREE.BufferAttribute(raw, 3));
  return { geo, initial: new Float32Array(raw) };
}

describe('motionController', () => {
  it('stays inactive in pose mode with zero jiggle', () => {
    const { geo, initial } = makeBipedGeometry('y');
    const ctrl = createMotionController();
    ctrl.attachMeshes([{ id: 'body', geo, isFace: false, upAxis: 'y' }]);

    expect(ctrl.isActive()).toBe(false);
    expect(ctrl.step(0.016)).toBe(false);
    const pos = geo.getAttribute('position').array as Float32Array;
    expect(Array.from(pos)).toEqual(Array.from(initial));
  });

  it('displaces vertices in idle mode and resets cleanly', () => {
    const { geo, initial } = makeBipedGeometry('y');
    const ctrl = createMotionController();
    ctrl.attachMeshes([{ id: 'body', geo, isFace: false, upAxis: 'y' }]);

    ctrl.setAnimationMode('idle');
    expect(ctrl.isActive()).toBe(true);
    for (let i = 0; i < 20; i += 1) ctrl.step(0.03);
    const afterIdle = new Float32Array(geo.getAttribute('position').array as Float32Array);
    expect(afterIdle[1 * 3 + 1]).not.toBeCloseTo(initial[1 * 3 + 1], 4);

    ctrl.resetToNeutralPose();
    const afterReset = geo.getAttribute('position').array as Float32Array;
    for (let i = 0; i < initial.length; i += 1) {
      expect(afterReset[i]).toBeCloseTo(initial[i], 6);
    }
  });

  it('jiggle impulse moves chest vertices without moving arms/back and settles (Y-up & Z-up)', () => {
    for (const upAxis of ['y', 'z'] as const) {
      const { geo, initial } = makeBipedGeometry(upAxis);
      const ctrl = createMotionController();
      ctrl.attachMeshes([{ id: 'body', geo, isFace: false, upAxis }]);
      ctrl.setJiggleIntensity(90);
      ctrl.triggerImpulse(1.0);

      for (let i = 0; i < 3; i += 1) ctrl.step(0.016);
      const pos = geo.getAttribute('position').array as Float32Array;
      const chestDist = Math.hypot(
        pos[2 * 3] - initial[2 * 3],
        pos[2 * 3 + 1] - initial[2 * 3 + 1],
        pos[2 * 3 + 2] - initial[2 * 3 + 2],
      );
      const armDist = Math.hypot(
        pos[4 * 3] - initial[4 * 3],
        pos[4 * 3 + 1] - initial[4 * 3 + 1],
        pos[4 * 3 + 2] - initial[4 * 3 + 2],
      );
      const backDist = Math.hypot(
        pos[5 * 3] - initial[5 * 3],
        pos[5 * 3 + 1] - initial[5 * 3 + 1],
        pos[5 * 3 + 2] - initial[5 * 3 + 2],
      );

      expect(chestDist).toBeGreaterThan(0.001);
      expect(armDist).toBeLessThan(1e-5);
      expect(backDist).toBeLessThan(1e-5);

      // Simulate settling over ~4s.
      for (let i = 0; i < 250; i += 1) ctrl.step(0.016);
      expect(ctrl.isActive()).toBe(false);
    }
  });

  it('skips deforming meshes listed in hiddenDrawIds', () => {
    const { geo, initial } = makeBipedGeometry('y');
    const ctrl = createMotionController();
    ctrl.attachMeshes([{ id: 'hidden-body', geo, isFace: false, upAxis: 'y' }]);
    ctrl.setAnimationMode('idle');
    const hidden = new Set(['hidden-body']);

    for (let i = 0; i < 10; i += 1) ctrl.step(0.03, hidden);
    const pos = geo.getAttribute('position').array as Float32Array;
    expect(Array.from(pos)).toEqual(Array.from(initial));
  });

  it('keeps separate GIMI face mesh locked to head/hair seam during idle (including tall-hat bounds)', () => {
    // Tall-hat / bunny-ear GIMI character: feet at y=0, chin/jaw at y=1.34, eye line at y=1.44,
    // forehead at y=1.52, tall hat/ears up to y=1.90.
    const bodyHeadPts: Array<[number, number, number]> = [
      [-0.08, 0.0, 0.0], // feet
      [0.08, 0.0, 0.0],
      [-0.08, 1.15, 0.08], // chest
      [0.08, 1.15, 0.08],
      [0.0, 1.34, 0.06], // idx 4: jaw/chin rim on Head mesh (matches face idx 0)
      [-0.06, 1.44, 0.05], // idx 5: cheek/bangs on Head mesh (matches face idx 1)
      [0.0, 1.52, 0.04], // idx 6: forehead hairline on Head mesh (matches face idx 2)
      [0.0, 1.9, 0.0], // tall hat / bunny ears peak
    ];
    const facePts: Array<[number, number, number]> = [
      [0.0, 1.34, 0.06], // idx 0: chin on FBX face mesh
      [-0.06, 1.44, 0.05], // idx 1: cheek on FBX face mesh
      [0.0, 1.52, 0.04], // idx 2: forehead on FBX face mesh
    ];

    const bodyGeo = new THREE.BufferGeometry();
    bodyGeo.setAttribute(
      'position',
      new THREE.BufferAttribute(new Float32Array(bodyHeadPts.flat()), 3),
    );
    const faceGeo = new THREE.BufferGeometry();
    faceGeo.setAttribute(
      'position',
      new THREE.BufferAttribute(new Float32Array(facePts.flat()), 3),
    );

    const ctrl = createMotionController();
    ctrl.attachMeshes([
      { id: 'ChioriHead', geo: bodyGeo, isFace: false, upAxis: 'y' },
      { id: 'fbx-face-fill-Chiori-0', geo: faceGeo, isFace: true, upAxis: 'y' },
    ]);
    ctrl.setAnimationMode('idle');

    for (let step = 0; step < 30; step += 1) {
      ctrl.step(0.03);
      const bPos = bodyGeo.getAttribute('position').array as Float32Array;
      const fPos = faceGeo.getAttribute('position').array as Float32Array;
      for (let k = 0; k < 3; k += 1) {
        const bi = (4 + k) * 3;
        const fi = k * 3;
        const gap = Math.hypot(
          bPos[bi]! - fPos[fi]!,
          bPos[bi + 1]! - fPos[fi + 1]!,
          bPos[bi + 2]! - fPos[fi + 2]!,
        );
        expect(gap).toBeLessThan(1e-5);
      }
    }

    // Confirm the head+face actually moved together during idle (not frozen).
    const fPos = faceGeo.getAttribute('position').array as Float32Array;
    const moved = Math.hypot(
      fPos[6]! - facePts[2]![0],
      fPos[7]! - facePts[2]![1],
      fPos[8]! - facePts[2]![2],
    );
    expect(moved).toBeGreaterThan(0.001);
  });

  it('lowers A-pose arms naturally close to hips with elbow bend, arm-length preservation, and cape/skirt isolation', () => {
    const h = 1.6;
    const shoulderY = h * 0.775;
    const shoulderX = h * 0.088;
    const pts: Array<[number, number, number]> = [
      // Feet & head to establish bounds [0..1.6]
      [-0.08, 0.0, 0.0],
      [0.08, 0.0, 0.0],
      [0.0, h, 0.0],
      // Hip/pelvis ring at y = 0.50*h (outer hip at 0.112*h)
      [-0.04, h * 0.5, 0.05],
      [0.04, h * 0.5, 0.05],
      [-0.08, h * 0.5, 0.04],
      [0.08, h * 0.5, 0.04],
      [-h * 0.112, h * 0.5, 0.02],
      [h * 0.112, h * 0.5, 0.02],
      // Chest center
      [-0.06, h * 0.69, 0.08],
      [0.06, h * 0.69, 0.08],
      // idx 11, 12: Left & Right shoulders
      [-shoulderX, shoulderY, 0.0],
      [shoulderX, shoulderY, 0.0],
      // idx 13, 14: Left & Right upper-arm / elbows in 32-deg A-pose
      [-h * 0.175, h * 0.64, 0.0],
      [h * 0.175, h * 0.64, 0.0],
      // idx 15, 16: Left & Right wrists / hands in 32-deg A-pose
      [-h * 0.265, h * 0.5, 0.0],
      [h * 0.265, h * 0.5, 0.0],
      // idx 17: Back cape behind right arm (must NOT be pulled by arm rotation)
      [h * 0.19, h * 0.6, -h * 0.18],
      // idx 18: Wide lower skirt well below right arm ray (must NOT be pulled by arm rotation)
      [h * 0.15, h * 0.34, 0.0],
    ];

    const geo = new THREE.BufferGeometry();
    geo.setAttribute('position', new THREE.BufferAttribute(new Float32Array(pts.flat()), 3));

    const ctrl = createMotionController();
    ctrl.attachMeshes([{ id: 'body', geo, isFace: false, upAxis: 'y' }]);
    ctrl.setAnimationMode('idle');

    // Frame 1 should ease in smoothly instead of snapping instantly.
    ctrl.step(0.016);
    const frame1Pos = new Float32Array(geo.getAttribute('position').array as Float32Array);
    const frame1HandShift = Math.abs(frame1Pos[16 * 3]! - pts[16]![0]);

    // Advance to steady-state idle (~0.6s).
    for (let i = 0; i < 20; i += 1) ctrl.step(0.03);
    const pos = geo.getAttribute('position').array as Float32Array;

    const rHandX = pos[16 * 3]!;
    const rHandY = pos[16 * 3 + 1]!;
    const rHandZ = pos[16 * 3 + 2]!;
    const lHandX = pos[15 * 3]!;
    const lHandY = pos[15 * 3 + 1]!;
    const steadyHandShift = Math.abs(rHandX - pts[16]![0]);

    // Smooth entrance ramp: frame 1 moved much less than steady-state drop.
    expect(frame1HandShift).toBeLessThan(steadyHandShift * 0.25);

    // Hands move substantially inward & downward toward hips without clipping inside the 0.112*h hip.
    expect(rHandX).toBeLessThan(h * 0.19);
    expect(rHandX).toBeGreaterThan(h * 0.118);
    expect(lHandX).toBeGreaterThan(-h * 0.19);
    expect(lHandX).toBeLessThan(-h * 0.118);
    expect(rHandY).toBeLessThan(pts[16]![1] - h * 0.02);
    expect(lHandY).toBeLessThan(pts[15]![1] - h * 0.02);

    // Natural gentle forward forearm/elbow bend (not cardboard-flat).
    expect(rHandZ).toBeGreaterThan(pts[16]![2] + h * 0.015);

    // True shoulder rotation preserves arm length (within 8% of rest length).
    const restLen = Math.hypot(pts[16]![0] - shoulderX, pts[16]![1] - shoulderY);
    const posedLen = Math.hypot(
      rHandX - pos[12 * 3]!,
      rHandY - pos[12 * 3 + 1]!,
      rHandZ - pos[12 * 3 + 2]!,
    );
    expect(Math.abs(posedLen - restLen) / restLen).toBeLessThan(0.08);

    // Back cape and lower skirt stay isolated from arm drop rotation.
    const capeShiftX = Math.abs(pos[17 * 3]! - pts[17]![0]);
    const skirtShiftX = Math.abs(pos[18 * 3]! - pts[18]![0]);
    expect(capeShiftX).toBeLessThan(h * 0.012);
    expect(skirtShiftX).toBeLessThan(h * 0.012);
  });

  it('preserves upper-arm roundness (no bicep pinch) and never dents side-chest or hip-belt on indexed meshes', () => {
    // Indexed torso + hip-belt + tubular right arm matching real AmberBunnyGirl proportions.
    const h = 1.54;
    const pts: Array<[number, number, number]> = [
      // 0..2: feet & head
      [-0.08, 0.0, 0.0],
      [0.08, 0.0, 0.0],
      [0.0, h, 0.0],
      // 3..6: torso core (ribcage + waist + hip + outer hip/star-buckle at x=0.205, y=0.85)
      [0.0, 1.05, 0.05], // 3: spine chest
      [0.125, 1.05, 0.03], // 4: outer side-chest / ribcage (must NOT be dented by arm!)
      [0.16, 0.85, 0.03], // 5: hip
      [0.205, 0.85, 0.02], // 6: outer hip / star buckle (must NOT be dented by arm!)
      // 7..8: shoulder ring at y=1.12 (inner clavicle x=0.115, shoulder socket x=0.155)
      [0.115, 1.12, 0.0], // 7
      [0.155, 1.12, 0.0], // 8
      // 9..10: upper-arm cross-section (inner bicep vs outer deltoid at same bone slice, diameter=0.072m)
      [0.165, 1.02, 0.0], // 9: inner bicep
      [0.232, 1.045, 0.0], // 10: outer bicep/deltoid
      // 11..12: elbow cross-section (diameter=0.068m)
      [0.235, 0.92, 0.0], // 11: inner elbow
      [0.298, 0.945, 0.0], // 12: outer elbow
      // 13..14: wrist/hand tips
      [0.33, 0.79, 0.0], // 13: inner wrist
      [0.385, 0.81, 0.0], // 14: outer wrist
      // Left mirror arm for symmetric bounds
      [-0.155, 1.12, 0.0], // 15
      [-0.265, 0.93, 0.0], // 16
      [-0.36, 0.8, 0.0], // 17
    ];

    // Connect torso separately from the arm tube (meeting only at shoulder 7-8).
    const indices = new Uint32Array([
      // Torso & hip triangles (NOT connected to forearm/hip gap!)
      0, 1, 3, 3, 4, 5, 4, 5, 6, 3, 4, 7,
      // Shoulder-to-arm tube triangles
      7, 8, 9, 8, 9, 10, 9, 10, 11, 10, 11, 12, 11, 12, 13, 12, 13, 14,
      // Left arm chain
      15, 16, 17,
    ]);

    const geo = new THREE.BufferGeometry();
    geo.setAttribute('position', new THREE.BufferAttribute(new Float32Array(pts.flat()), 3));
    geo.setIndex(new THREE.BufferAttribute(indices, 1));

    const ctrl = createMotionController();
    ctrl.attachMeshes([{ id: 'AmberBody', geo, isFace: false, upAxis: 'y' }]);
    ctrl.setAnimationMode('idle');
    for (let i = 0; i < 20; i += 1) ctrl.step(0.03);

    const pos = geo.getAttribute('position').array as Float32Array;
    const dist = (a: number, b: number) =>
      Math.hypot(
        pos[a * 3]! - pos[b * 3]!,
        pos[a * 3 + 1]! - pos[b * 3 + 1]!,
        pos[a * 3 + 2]! - pos[b * 3 + 2]!,
      );
    const restDist = (a: number, b: number) =>
      Math.hypot(pts[a]![0] - pts[b]![0], pts[a]![1] - pts[b]![1], pts[a]![2] - pts[b]![2]);

    // 1. Side-chest (4) & outer hip/buckle (6) must keep exact distance to torso core (3 & 5) — ZERO dent!
    expect(Math.abs(dist(3, 4) - restDist(3, 4))).toBeLessThan(0.004);
    expect(Math.abs(dist(5, 6) - restDist(5, 6))).toBeLessThan(0.004);

    // 2. Upper-arm cross-section (9-10) & elbow cross-section (11-12) must stay round (NO bicep pinch!).
    const bicepRatio = dist(9, 10) / restDist(9, 10);
    const elbowRatio = dist(11, 12) / restDist(11, 12);
    expect(bicepRatio).toBeGreaterThan(0.9);
    expect(bicepRatio).toBeLessThan(1.1);
    expect(elbowRatio).toBeGreaterThan(0.92);
    expect(elbowRatio).toBeLessThan(1.08);

    // 3. Hand (14) still lowers cleanly closer to the hip without crossing inside hip (x=0.205).
    expect(pos[14 * 3]!).toBeLessThan(pts[14]![0] - 0.08);
    expect(pos[14 * 3]!).toBeGreaterThan(pts[6]![0] + 0.005);
  });

  it('auto-fits arms tightly beside narrow waist/hips while clearing extra-curvy hips and curling fingers naturally (pinky > index)', () => {
    const h = 1.6;
    const pts: Array<[number, number, number]> = [
      // 0..2: feet & head
      [-0.08, 0.0, 0.0],
      [0.08, 0.0, 0.0],
      [0.0, h, 0.0],
      // 3..6: narrow waist (x=0.125) and sleek hips (x=0.165)
      [-0.125, h * 0.61, 0.02],
      [0.125, h * 0.61, 0.02],
      [-0.165, h * 0.48, 0.02],
      [0.165, h * 0.48, 0.02],
      // 7..10: Right arm shoulder -> elbow -> wrist -> knuckle (34-deg A-pose)
      [0.115, h * 0.77, 0.0], // 7: shoulder
      [0.24, h * 0.61, 0.0], // 8: elbow
      [0.34, h * 0.49, 0.0], // 9: wrist
      [0.375, h * 0.45, 0.0], // 10: MCP knuckle center
      // 11..12: Right palm width (solid, must not squash)
      [0.36, h * 0.465, 0.025], // 11: palm front
      [0.36, h * 0.465, -0.025], // 12: palm back
      // 13..14: Splayed right fingertips (13 = index at +Z, 14 = pinky at -Z)
      [0.415, h * 0.4, 0.045], // 13: index fingertip (+Z)
      [0.415, h * 0.4, -0.045], // 14: pinky fingertip (-Z)
      // 15..17: Mirror left arm for symmetric bounds
      [-0.115, h * 0.77, 0.0],
      [-0.24, h * 0.61, 0.0],
      [-0.415, h * 0.4, 0.0],
    ];

    const indices = new Uint32Array([
      0, 1, 3, 3, 4, 5, 4, 5, 6, 7, 8, 9, 8, 9, 10, 9, 10, 11, 9, 10, 12, 10, 11, 13, 10, 12, 14,
      15, 16, 17,
    ]);

    const geo = new THREE.BufferGeometry();
    geo.setAttribute('position', new THREE.BufferAttribute(new Float32Array(pts.flat()), 3));
    geo.setIndex(new THREE.BufferAttribute(indices, 1));

    const ctrl = createMotionController();
    ctrl.attachMeshes([{ id: 'body', geo, isFace: false, upAxis: 'y' }]);
    ctrl.setAnimationMode('idle');
    for (let i = 0; i < 20; i += 1) ctrl.step(0.03);

    const pos = geo.getAttribute('position').array as Float32Array;
    const wristX = pos[9 * 3]!;
    const knuckleX = pos[10 * 3]!;
    const indexX = pos[13 * 3]!;
    const pinkyX = pos[14 * 3]!;
    const indexZ = pos[13 * 3 + 2]!;
    const pinkyZ = pos[14 * 3 + 2]!;

    // 1. Tight waist/hip auto-fit: wrist hugs closely beside the 0.165m hip (within ~4.5cm, zero clip).
    expect(wristX).toBeLessThan(0.165 + 0.048);
    expect(wristX).toBeGreaterThan(0.165 + 0.005);

    // 2. Natural inward finger curl: fingertips curl inward toward the thigh relative to knuckle.
    const indexCurlIn = knuckleX - indexX;
    const pinkyCurlIn = knuckleX - pinkyX;
    expect(indexCurlIn).toBeGreaterThan(0.01);
    expect(pinkyCurlIn).toBeGreaterThan(indexCurlIn + 0.005);

    // 3. Starfish finger spread narrows gently along Z (more natural relaxed fingers).
    const restZSpread = pts[13]![2] - pts[14]![2];
    const posedZSpread = indexZ - pinkyZ;
    expect(posedZSpread).toBeLessThan(restZSpread * 0.95);
    expect(posedZSpread).toBeGreaterThan(restZSpread * 0.65);

    // 4. Palm thickness stays solid (no squashing).
    const restPalm = Math.hypot(
      pts[11]![0] - pts[12]![0],
      pts[11]![1] - pts[12]![1],
      pts[11]![2] - pts[12]![2],
    );
    const posedPalm = Math.hypot(
      pos[11 * 3]! - pos[12 * 3]!,
      pos[11 * 3 + 1]! - pos[12 * 3 + 1]!,
      pos[11 * 3 + 2]! - pos[12 * 3 + 2]!,
    );
    expect(Math.abs(posedPalm - restPalm) / restPalm).toBeLessThan(0.08);
  });

  it('defers arm segmentation and mask building lazily while in pose mode with zero jiggle', () => {
    const segSpy = vi.spyOn(armSegmentation, 'buildGlobalArmSegmentation');
    try {
      const { geo } = makeBipedGeometry('y');
      const ctrl = createMotionController();
      ctrl.attachMeshes([{ id: 'body', geo, isFace: false, upAxis: 'y' }]);

      // In pose mode with jiggleIntensity === 0, attachMeshes and step() must NOT run arm segmentation.
      expect(ctrl.step(0.016)).toBe(false);
      expect(segSpy).not.toHaveBeenCalled();

      // Updating base positions while inactive also stays lazy.
      const updated = new Float32Array(geo.getAttribute('position').array as Float32Array);
      updated[2 * 3 + 2] = 0.12;
      ctrl.updateBasePositionsBatch([{ index: 0, positions: updated }]);
      expect(ctrl.step(0.016)).toBe(false);
      expect(segSpy).not.toHaveBeenCalled();

      // Transitioning to idle materializes bounds & masks cleanly.
      ctrl.setAnimationMode('idle');
      expect(segSpy).toHaveBeenCalledTimes(1);
      expect(ctrl.step(0.03)).toBe(true);
    } finally {
      segSpy.mockRestore();
    }
  });

  it('recomputes body contour clearance across updateBasePositionsBatch without losing arm tracking', () => {
    const h = 1.6;
    const pts: Array<[number, number, number]> = [
      [-0.08, 0.0, 0.0],
      [0.08, 0.0, 0.0],
      [0.0, h, 0.0],
      [-0.12, h * 0.61, 0.02],
      [0.12, h * 0.61, 0.02],
      [-0.14, h * 0.48, 0.02],
      [0.14, h * 0.48, 0.02],
      [0.115, h * 0.77, 0.0],
      [0.24, h * 0.61, 0.0],
      [0.34, h * 0.49, 0.0],
      [0.39, h * 0.43, 0.0],
      [-0.115, h * 0.77, 0.0],
      [-0.24, h * 0.61, 0.0],
      [-0.39, h * 0.43, 0.0],
    ];
    const indices = new Uint32Array([0, 1, 3, 3, 4, 5, 4, 5, 6, 7, 8, 9, 8, 9, 10, 11, 12, 13]);
    const geo = new THREE.BufferGeometry();
    geo.setAttribute('position', new THREE.BufferAttribute(new Float32Array(pts.flat()), 3));
    geo.setIndex(new THREE.BufferAttribute(indices, 1));

    const ctrl = createMotionController();
    ctrl.attachMeshes([{ id: 'body', geo, isFace: false, upAxis: 'y' }]);
    const slimBounds = ctrl.getBounds()!;
    const slimDrop = slimBounds.rightArm.shoulderDropAngle;

    // Widen hips via updateBasePositionsBatch (same topology) -> shoulder drop must decrease to clear wider hips.
    const widened = new Float32Array(pts.flat());
    widened[5 * 3] = -0.22;
    widened[6 * 3] = 0.22;
    ctrl.updateBasePositionsBatch([{ index: 0, positions: widened }]);
    const curvyBounds = ctrl.getBounds()!;

    expect(curvyBounds.hipHalfWidth).toBeGreaterThan(slimBounds.hipHalfWidth + 0.03);
    expect(curvyBounds.rightArm.shoulderDropAngle).toBeLessThan(slimDrop);
  });
});
