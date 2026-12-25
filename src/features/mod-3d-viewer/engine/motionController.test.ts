import { describe, expect, it } from 'vitest';
import * as THREE from 'three';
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
});
