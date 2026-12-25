import type { BufferAttribute, BufferGeometry } from 'three';
import type { FbxRigRetargeter } from './fbxRigRetargeter';
import { fromCanonical, smoothstep, toCanonical, wendlandC2 } from './meshMath';
import type { Mod3dAnimationMode } from './webGpuEngineTypes';

export interface MotionMeshEntry {
  id: string;
  geo: BufferGeometry;
  isFace: boolean;
  upAxis: 'y' | 'z';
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
  headMask: Float32Array;
  armMaskL: Float32Array;
  armMaskR: Float32Array;
  legMaskL: Float32Array;
  legMaskR: Float32Array;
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
}

function computeCanonicalBounds(entries: readonly TrackedMeshState[]): CharacterBounds {
  let minX = Infinity;
  let maxX = -Infinity;
  let minY = Infinity;
  let maxY = -Infinity;
  let minZ = Infinity;
  let maxZ = -Infinity;
  for (const m of entries) {
    const pos = m.basePositions;
    for (let i = 0; i < pos.length; i += 3) {
      const [x, y, z] = toCanonical(pos[i]!, pos[i + 1]!, pos[i + 2]!, m.upAxis);
      if (x < minX) minX = x;
      if (x > maxX) maxX = x;
      if (y < minY) minY = y;
      if (y > maxY) maxY = y;
      if (z < minZ) minZ = z;
      if (z > maxZ) maxZ = z;
    }
  }
  if (!Number.isFinite(minY)) {
    return {
      minX: -0.5,
      maxX: 0.5,
      minY: 0,
      maxY: 1.6,
      minZ: -0.2,
      maxZ: 0.2,
      centerX: 0,
      centerZ: 0,
      height: 1.6,
    };
  }
  return {
    minX,
    maxX,
    minY,
    maxY,
    minZ,
    maxZ,
    centerX: (minX + maxX) * 0.5,
    centerZ: (minZ + maxZ) * 0.5,
    height: Math.max(maxY - minY, 0.001),
  };
}

function buildMasksForMesh(mesh: TrackedMeshState, bounds: CharacterBounds): void {
  const vCount = Math.floor(mesh.basePositions.length / 3);
  const { minY, height, centerX, centerZ } = bounds;
  // Anatomical bust center (~67.5% height) with tight arm guard so inner arms never jiggle.
  const chestY = minY + height * 0.675;
  const chestCenterOffsetX = height * 0.044;
  const chestRadX = height * 0.064;
  const chestRadY = height * 0.078;
  const chestRadZ = height * 0.085;
  const armGuardX = height * 0.105;
  const chestCenterZ = centerZ + height * 0.055;

  for (let i = 0; i < vCount; i += 1) {
    const [x, y, z] = toCanonical(
      mesh.basePositions[i * 3]!,
      mesh.basePositions[i * 3 + 1]!,
      mesh.basePositions[i * 3 + 2]!,
      mesh.upAxis,
    );
    const yNorm = (y - minY) / height;
    const dxCenter = x - centerX;
    const absDx = Math.abs(dxCenter);

    mesh.torsoMask[i] = smoothstep(0.46, 0.8, yNorm);
    mesh.headMask[i] = mesh.isFace ? 1 : smoothstep(0.81, 0.88, yNorm);

    if (!mesh.isFace) {
      const armGuard = 1 - smoothstep(armGuardX * 0.78, armGuardX, absDx);
      const backGuard = smoothstep(centerZ + height * 0.005, centerZ + height * 0.04, z);
      const guard = armGuard * backGuard;
      if (guard > 1e-4) {
        const dLx = (x - (centerX - chestCenterOffsetX)) / chestRadX;
        const dRx = (x - (centerX + chestCenterOffsetX)) / chestRadX;
        const dy = (y - chestY) / chestRadY;
        const dz = (z - chestCenterZ) / chestRadZ;
        mesh.chestMaskL[i] = wendlandC2(Math.sqrt(dLx * dLx + dy * dy + dz * dz)) * guard;
        mesh.chestMaskR[i] = wendlandC2(Math.sqrt(dRx * dRx + dy * dy + dz * dz)) * guard;
      } else {
        mesh.chestMaskL[i] = 0;
        mesh.chestMaskR[i] = 0;
      }

      // Arms sit laterally outside torso (absDx > 0.105*h) between wrist & shoulder height.
      const armLat = smoothstep(height * 0.098, height * 0.135, absDx);
      const armVert = smoothstep(0.36, 0.44, yNorm) * (1 - smoothstep(0.77, 0.84, yNorm));
      const armWeight = armLat * armVert;
      if (armWeight > 1e-4) {
        const leftFrac = 1 - smoothstep(-0.01, 0.01, dxCenter);
        mesh.armMaskL[i] = armWeight * leftFrac;
        mesh.armMaskR[i] = armWeight * (1 - leftFrac);
      } else {
        mesh.armMaskL[i] = 0;
        mesh.armMaskR[i] = 0;
      }

      const legRamp = 1 - smoothstep(0.42, 0.51, yNorm);
      if (legRamp > 1e-4) {
        const leftFrac = 1 - smoothstep(-0.01, 0.01, dxCenter);
        mesh.legMaskL[i] = legRamp * leftFrac;
        mesh.legMaskR[i] = legRamp * (1 - leftFrac);
      } else {
        mesh.legMaskL[i] = 0;
        mesh.legMaskR[i] = 0;
      }
    }
  }
}

export interface MotionController {
  attachMeshes: (entries: readonly MotionMeshEntry[]) => void;
  updateBasePositions: (index: number, nextPositions: Float32Array) => void;
  getBounds: () => CharacterBounds | null;
  setRig: (rig: FbxRigRetargeter | null) => void;
  getRig: () => FbxRigRetargeter | null;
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
  let rig: FbxRigRetargeter | null = null;
  let mode: Mod3dAnimationMode = 'pose';
  let jiggleIntensity = 0;
  let elapsedSec = 0;
  let prevVerticalAccelY = 0;
  let wasDeformed = false;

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
    if (rig) {
      rig.reset();
      return;
    }
    for (const m of tracked) {
      const posAttr = m.geo.getAttribute('position') as BufferAttribute | undefined;
      if (!posAttr) continue;
      (posAttr.array as Float32Array).set(m.basePositions);
      posAttr.needsUpdate = true;
    }
  };

  return {
    attachMeshes(entries) {
      rig?.dispose();
      rig = null;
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
          headMask: new Float32Array(vCount),
          armMaskL: new Float32Array(vCount),
          armMaskR: new Float32Array(vCount),
          legMaskL: new Float32Array(vCount),
          legMaskR: new Float32Array(vCount),
        };
      });
      bounds = tracked.length > 0 ? computeCanonicalBounds(tracked) : null;
      if (bounds) {
        for (const m of tracked) {
          buildMasksForMesh(m, bounds);
        }
      }
      wasDeformed = false;
    },
    updateBasePositions(index, nextPositions) {
      const m = tracked[index];
      if (!m || m.basePositions.length !== nextPositions.length) return;
      m.basePositions.set(nextPositions);
      if (bounds) {
        buildMasksForMesh(m, bounds);
      }
    },
    getBounds: () => bounds,
    setRig(nextRig) {
      rig?.dispose();
      rig = nextRig;
    },
    getRig: () => rig,
    setAnimationMode(nextMode) {
      mode = nextMode;
      if (mode === 'pose' && !isSpringMoving(springL) && !isSpringMoving(springR)) {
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
      if (jiggleIntensity <= 0 || dtSec <= 0) return;
      const vel = Math.max(-80, Math.min(80, dx / Math.max(dtSec, 0.016))) * 0.004;
      const scale = jiggleIntensity / 100;
      springL.vz += Math.abs(vel) * scale * 0.3;
      springR.vz += Math.abs(vel) * scale * 0.3;
      springL.vy += vel * scale * 0.12;
      springR.vy -= vel * scale * 0.12;
    },
    isActive() {
      if (tracked.length === 0) return false;
      if (mode !== 'pose') return true;
      return isSpringMoving(springL) || isSpringMoving(springR) || wasDeformed;
    },
    step(rawDt, hiddenDrawIds) {
      if (tracked.length === 0 || !bounds) return false;
      const dt = Math.min(0.05, Math.max(0.001, rawDt));
      const intensityNorm = jiggleIntensity / 100;

      // Update animation phase & spring external excitation.
      let bobY = 0;
      let breath = 0;
      let swayX = 0;
      if (mode === 'idle') {
        elapsedSec += dt;
        breath = Math.sin(elapsedSec * 1.65);
        swayX = Math.sin(elapsedSec * 0.72) * bounds.height * 0.0038;
        bobY = breath * bounds.height * 0.0014;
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
      if (mode === 'pose' && !springActive) {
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

      // Prefer real FBX skeleton skinning when loaded for idle.
      if (rig && mode === 'idle') {
        rig.step(dt, 'idle', elapsedSec, { y: jLy, z: jLz }, { y: jRy, z: jRz }, hiddenDrawIds);
        wasDeformed = true;
        return true;
      }

      const shoulderY = bounds.minY + bounds.height * 0.77;
      const neckY = bounds.minY + bounds.height * 0.83;

      const rotateAroundX = (
        py: number,
        pz: number,
        pivotY: number,
        pivotZ: number,
        angle: number,
      ): [number, number] => {
        const c = Math.cos(angle);
        const s = Math.sin(angle);
        const ry = py - pivotY;
        const rz = pz - pivotZ;
        return [pivotY + ry * c - rz * s, pivotZ + ry * s + rz * c];
      };

      const rotateAroundY = (
        px: number,
        pz: number,
        pivotX: number,
        pivotZ: number,
        angle: number,
      ): [number, number] => {
        const c = Math.cos(angle);
        const s = Math.sin(angle);
        const rx = px - pivotX;
        const rz = pz - pivotZ;
        return [pivotX + rx * c + rz * s, pivotZ - rx * s + rz * c];
      };

      for (const m of tracked) {
        if (hiddenDrawIds?.has(m.id)) continue;
        const posAttr = m.geo.getAttribute('position') as BufferAttribute | undefined;
        if (!posAttr) continue;
        const arr = posAttr.array as Float32Array;
        const base = m.basePositions;
        const vCount = Math.floor(base.length / 3);
        const h = bounds.height;

        for (let i = 0; i < vCount; i += 1) {
          const [bx, by, bz] = toCanonical(
            base[i * 3]!,
            base[i * 3 + 1]!,
            base[i * 3 + 2]!,
            m.upAxis,
          );
          let px = bx;
          let py = by;
          let pz = bz;

          const tm = m.torsoMask[i]!;
          const hm = m.headMask[i]!;
          const amL = m.armMaskL[i]!;
          const amR = m.armMaskR[i]!;

          if (mode === 'idle') {
            // Subtle, grounded weight shift & chest breathing (feet stay planted).
            px += swayX * tm;
            py += breath * h * 0.0016 * tm;
            pz += breath * h * 0.0028 * tm * (bz > bounds.centerZ ? 1 : 0.15);

            // Soft relaxed arm breathing sway (slight natural hang inward/downward, never stiff).
            const armW = amL + amR;
            if (armW > 1e-4) {
              const armSpan = Math.max(0, (shoulderY - by) / (h * 0.35));
              const armSign = amL > amR ? -1 : 1;
              px += -armSign * armSpan * h * 0.012 * armW;
              py -= armSpan * h * 0.005 * armW;
              pz += (0.01 * armSpan + breath * 0.004 * armSpan) * h * armW;
            }

            // Gentle head micro-nod & tilt.
            if (hm > 1e-4) {
              const nod = Math.sin(elapsedSec * 1.1) * 0.025 * hm;
              const [ny, nz] = rotateAroundX(py, pz, neckY, bounds.centerZ, nod);
              py = ny;
              pz = nz;
              const yaw = Math.sin(elapsedSec * 0.55) * 0.035 * hm;
              const [nx, nz2] = rotateAroundY(px, pz, bounds.centerX, bounds.centerZ, yaw);
              px = nx;
              pz = nz2;
            }
          }

          const cL = m.chestMaskL[i]!;
          const cR = m.chestMaskR[i]!;
          if (cL > 1e-4 || cR > 1e-4) {
            py += cL * jLy + cR * jRy;
            pz += cL * jLz + cR * jRz;
          }

          const [nx, ny, nz] = fromCanonical(px, py, pz, m.upAxis);
          arr[i * 3] = nx;
          arr[i * 3 + 1] = ny;
          arr[i * 3 + 2] = nz;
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
      prevVerticalAccelY = 0;
      if (wasDeformed) {
        restoreAllBasePositions();
        wasDeformed = false;
      }
    },
    dispose() {
      rig?.dispose();
      rig = null;
      tracked = [];
      bounds = null;
    },
  };
}
