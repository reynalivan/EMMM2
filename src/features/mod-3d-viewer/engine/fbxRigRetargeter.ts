import type {
  AnimationClip,
  AnimationMixer,
  Bone,
  BufferGeometry,
  Matrix4,
  Object3D,
  Vector3,
} from 'three';
import {
  BODY_SUBMESH_RE,
  EXCLUDE_FBX_EFFECT_RE,
  fromCanonical,
  resolveFbxToModTransform,
  toCanonical,
} from './meshMath';

type ThreeNamespace = typeof import('three');

export interface RigMeshBinding {
  id: string;
  geo: BufferGeometry;
  basePositions: Float32Array;
  upAxis: 'y' | 'z';
  boneIndices: Uint16Array;
  boneWeights: Float32Array;
}

export interface MixamoLoadResult {
  clipName: string;
  matchedBones: number;
}

export interface FbxRigRetargeter {
  hasRig: () => boolean;
  loadMixamoFile: (file: File) => Promise<MixamoLoadResult>;
  hasMixamoClip: () => boolean;
  step: (
    dt: number,
    mode: 'idle' | 'walk' | 'mixamo',
    elapsedSec: number,
    jiggleOffsetL: { y: number; z: number },
    jiggleOffsetR: { y: number; z: number },
    hiddenDrawIds?: ReadonlySet<string>,
  ) => boolean;
  reset: () => void;
  dispose: () => void;
}

const MIXAMO_TO_BIP_SUFFIX: Readonly<Record<string, string>> = {
  hips: 'Pelvis',
  spine: 'Spine',
  spine1: 'Spine1',
  spine2: 'Spine2',
  neck: 'Neck',
  head: 'Head',
  leftshoulder: 'L_Clavicle',
  leftarm: 'L_UpperArm',
  leftforearm: 'L_Forearm',
  lefthand: 'L_Hand',
  rightshoulder: 'R_Clavicle',
  rightarm: 'R_UpperArm',
  rightforearm: 'R_Forearm',
  righthand: 'R_Hand',
  leftupleg: 'L_Thigh',
  leftleg: 'L_Calf',
  leftfoot: 'L_Foot',
  lefttoebase: 'L_Toe0',
  rightupleg: 'R_Thigh',
  rightleg: 'R_Calf',
  rightfoot: 'R_Foot',
  righttoebase: 'R_Toe0',
};

function normalizeBoneName(name: string): string {
  return name.toLowerCase().replace(/[^a-z0-9]/g, '');
}

function findMatchingBone(bones: readonly Bone[], key: string): Bone | null {
  const lower = key.toLowerCase();
  return (
    bones.find((b) => b.name.toLowerCase() === `bip001_${lower}`) ??
    bones.find((b) => b.name.toLowerCase().endsWith(lower)) ??
    null
  );
}

function remapMixamoTrackName(rawTrackName: string, bones: readonly Bone[]): string | null {
  const dotIdx = rawTrackName.lastIndexOf('.');
  if (dotIdx <= 0) return null;
  const bonePart = rawTrackName.slice(0, dotIdx);
  const propPart = rawTrackName.slice(dotIdx + 1);
  // Skip root position tracks except hips to avoid flying meshes away from origin.
  if (propPart === 'scale') return null;

  const cleaned = bonePart.replace(/^mixamorig\d*:?/i, '');
  const norm = normalizeBoneName(cleaned);
  const bipSuffix = MIXAMO_TO_BIP_SUFFIX[norm];
  if (bipSuffix) {
    if (propPart === 'position' && bipSuffix !== 'Pelvis') return null;
    const target = findMatchingBone(bones, bipSuffix);
    return target ? `${target.name}.${propPart}` : null;
  }
  const direct = bones.find((b) => normalizeBoneName(b.name) === normalizeBoneName(bonePart));
  if (!direct) return null;
  if (propPart === 'position') return null;
  return `${direct.name}.${propPart}`;
}

export async function createFbxRigRetargeter(
  THREE: ThreeNamespace,
  fbxBytes: Uint8Array,
  meshes: ReadonlyArray<{
    id: string;
    geo: BufferGeometry;
    basePositions: Float32Array;
    upAxis: 'y' | 'z';
  }>,
  modBounds: { minX: number; minY: number; minZ: number; maxX: number; maxY: number; maxZ: number },
): Promise<FbxRigRetargeter | null> {
  const { FBXLoader } = await import('three/examples/jsm/loaders/FBXLoader.js');
  const root = new FBXLoader().parse(fbxBytes.slice().buffer, '');
  root.updateMatrixWorld(true);

  const uniqueBones: Bone[] = [];
  const seenNames = new Set<string>();
  root.traverse((obj: Object3D) => {
    if ((obj as Bone).isBone && obj.name && !seenNames.has(obj.name)) {
      seenNames.add(obj.name);
      uniqueBones.push(obj as Bone);
    }
  });
  if (uniqueBones.length < 8) return null;

  const modHeight = Math.max(modBounds.maxY - modBounds.minY, 0.001);
  const fbxRefMeshes: InstanceType<typeof THREE.Mesh>[] = [];
  const fbxAllMeshes: InstanceType<typeof THREE.Mesh>[] = [];
  root.traverse((obj: Object3D) => {
    if (obj instanceof THREE.Mesh && obj.geometry) {
      const name = obj.name || obj.parent?.name || '';
      if (!EXCLUDE_FBX_EFFECT_RE.test(name)) {
        fbxAllMeshes.push(obj);
        if (BODY_SUBMESH_RE.test(name)) fbxRefMeshes.push(obj);
      }
    }
  });
  const alignMeshes = fbxRefMeshes.length > 0 ? fbxRefMeshes : fbxAllMeshes;
  const { scaleFactor, flipX, offsetX, offsetY, offsetZ } = resolveFbxToModTransform(
    alignMeshes,
    meshes.map((m) => ({ positions: m.basePositions, upAxis: m.upAxis })),
    { ...modBounds, height: modHeight },
    THREE,
  );

  root.scale.set(flipX ? -scaleFactor : scaleFactor, scaleFactor, scaleFactor);
  root.position.set(offsetX, offsetY, offsetZ);
  root.updateMatrixWorld(true);

  // Cache bind-pose rotations, inverse world matrices & inverse world quaternions per bone.
  const bindPos: Vector3[] = uniqueBones.map((b) => b.getWorldPosition(new THREE.Vector3()));
  const bindInvMatrices: Matrix4[] = uniqueBones.map((b) =>
    new THREE.Matrix4().copy(b.matrixWorld).invert(),
  );
  const bindWorldQuatInv = uniqueBones.map((b) =>
    b.getWorldQuaternion(new THREE.Quaternion()).invert(),
  );
  const boneIndexMap = new Map<Bone, number>();
  uniqueBones.forEach((b, idx) => boneIndexMap.set(b, idx));
  const bindLocalQuats = uniqueBones.map((b) => b.quaternion.clone());
  const bindLocalPositions = uniqueBones.map((b) => b.position.clone());
  const centerX = (modBounds.minX + modBounds.maxX) * 0.5;
  const centerZ = (modBounds.minZ + modBounds.maxZ) * 0.5;
  const breastArmGuardX = modHeight * 0.105;

  // Pick anatomical core bones only (ignore finger/accessory clutter for clean weight transfer).
  const coreBoneIndices: number[] = [];
  uniqueBones.forEach((b, idx) => {
    if (
      /pelvis|spine|neck|head|clavicle|upperarm|forearm|hand|thigh|calf|foot|toe0|breast/i.test(
        b.name,
      ) &&
      !/finger/i.test(b.name)
    ) {
      coreBoneIndices.push(idx);
    }
  });
  const activeBoneIndices =
    coreBoneIndices.length >= 6 ? coreBoneIndices : uniqueBones.map((_, i) => i);

  // Precompute 2-bone spatial skinning weights per vertex.
  const bindings: RigMeshBinding[] = meshes.map((m) => {
    const vCount = Math.floor(m.basePositions.length / 3);
    const boneIndices = new Uint16Array(vCount * 2);
    const boneWeights = new Float32Array(vCount * 2);

    for (let i = 0; i < vCount; i += 1) {
      const [vx, vy, vz] = toCanonical(
        m.basePositions[i * 3]!,
        m.basePositions[i * 3 + 1]!,
        m.basePositions[i * 3 + 2]!,
        m.upAxis,
      );
      const isLeft = vx < centerX - 0.025;
      const isRight = vx > centerX + 0.025;

      let bestIdx = activeBoneIndices[0]!;
      let bestDist2 = Infinity;
      let secondIdx = bestIdx;
      let secondDist2 = Infinity;

      for (let k = 0; k < activeBoneIndices.length; k += 1) {
        const bIdx = activeBoneIndices[k]!;
        const bp = bindPos[bIdx]!;
        const bName = uniqueBones[bIdx]!.name;
        const dx = vx - bp.x;
        const dy = vy - bp.y;
        const dz = vz - bp.z;
        let d2 = dx * dx + dy * dy + dz * dz;
        // True spatial hemisphere guard derived from actual bone side (handles both +X/-X rigs).
        const boneSide = bp.x - centerX;
        if (isLeft && boneSide > 0.025) d2 *= 9;
        if (isRight && boneSide < -0.025) d2 *= 9;
        // Prevent Breast bones from pulling inner upper-arm or back vertices.
        if (/breast/i.test(bName)) {
          if (Math.abs(vx - centerX) > breastArmGuardX || vz < centerZ + modHeight * 0.01) {
            d2 *= 36;
          }
        }
        if (d2 < bestDist2) {
          secondIdx = bestIdx;
          secondDist2 = bestDist2;
          bestIdx = bIdx;
          bestDist2 = d2;
        } else if (d2 < secondDist2) {
          secondIdx = bIdx;
          secondDist2 = d2;
        }
      }

      const w0 = 1 / Math.max(Math.sqrt(bestDist2), 0.02);
      const w1 = 1 / Math.max(Math.sqrt(secondDist2), 0.02);
      const wSum = w0 + w1;
      boneIndices[i * 2] = bestIdx;
      boneIndices[i * 2 + 1] = secondIdx;
      boneWeights[i * 2] = w0 / wSum;
      boneWeights[i * 2 + 1] = w1 / wSum;
    }

    return {
      id: m.id,
      geo: m.geo,
      basePositions: m.basePositions,
      upAxis: m.upAxis,
      boneIndices,
      boneWeights,
    };
  });

  const boneRefs = {
    pelvis: findMatchingBone(uniqueBones, 'Pelvis'),
    spine: findMatchingBone(uniqueBones, 'Spine'),
    spine1: findMatchingBone(uniqueBones, 'Spine1'),
    spine2: findMatchingBone(uniqueBones, 'Spine2'),
    neck: findMatchingBone(uniqueBones, 'Neck'),
    head: findMatchingBone(uniqueBones, 'Head'),
    lClav: findMatchingBone(uniqueBones, 'L_Clavicle'),
    rClav: findMatchingBone(uniqueBones, 'R_Clavicle'),
    lArm: findMatchingBone(uniqueBones, 'L_UpperArm'),
    rArm: findMatchingBone(uniqueBones, 'R_UpperArm'),
    lFore: findMatchingBone(uniqueBones, 'L_Forearm'),
    rFore: findMatchingBone(uniqueBones, 'R_Forearm'),
    lThigh: findMatchingBone(uniqueBones, 'L_Thigh'),
    rThigh: findMatchingBone(uniqueBones, 'R_Thigh'),
    lCalf: findMatchingBone(uniqueBones, 'L_Calf'),
    rCalf: findMatchingBone(uniqueBones, 'R_Calf'),
    breastL: findMatchingBone(uniqueBones, 'Breast_L_A01'),
    breastR: findMatchingBone(uniqueBones, 'Breast_R_A01'),
  };

  let mixer: AnimationMixer | null = null;
  let activeClip: AnimationClip | null = null;

  const skinMatrices: Matrix4[] = uniqueBones.map(() => new THREE.Matrix4());
  const tmpV = new THREE.Vector3();
  const tmpA = new THREE.Vector3();
  const tmpB = new THREE.Vector3();
  const tmpAxis = new THREE.Vector3();
  const deltaQuat = new THREE.Quaternion();
  const worldX = new THREE.Vector3(1, 0, 0);
  const worldY = new THREE.Vector3(0, 1, 0);
  const worldZ = new THREE.Vector3(0, 0, 1);

  const restoreBindPose = () => {
    for (let i = 0; i < uniqueBones.length; i += 1) {
      uniqueBones[i]!.quaternion.copy(bindLocalQuats[i]!);
      uniqueBones[i]!.position.copy(bindLocalPositions[i]!);
    }
    root.updateMatrixWorld(true);
  };

  /**
   * Rotates a bone around a world-space axis (X=pitch, Y=yaw, Z=roll) in its bind-pose frame.
   * Works consistently across Bip001, Mixamo, and Unity skeletons regardless of bone local roll.
   */
  const applyWorldAxisDelta = (bone: Bone | null, axis: Vector3, angleRad: number) => {
    if (!bone || Math.abs(angleRad) < 1e-6) return;
    const idx = boneIndexMap.get(bone);
    if (idx === undefined) return;
    tmpAxis.copy(axis).applyQuaternion(bindWorldQuatInv[idx]!).normalize();
    deltaQuat.setFromAxisAngle(tmpAxis, angleRad);
    bone.quaternion.multiply(deltaQuat);
  };

  const applySkinToMeshes = (hiddenDrawIds?: ReadonlySet<string>) => {
    root.updateMatrixWorld(true);
    for (let i = 0; i < uniqueBones.length; i += 1) {
      skinMatrices[i]!.multiplyMatrices(uniqueBones[i]!.matrixWorld, bindInvMatrices[i]!);
    }
    for (const binding of bindings) {
      if (hiddenDrawIds?.has(binding.id)) continue;
      const posAttr = binding.geo.getAttribute('position');
      if (!posAttr) continue;
      const arr = posAttr.array as Float32Array;
      const vCount = Math.floor(binding.basePositions.length / 3);
      for (let i = 0; i < vCount; i += 1) {
        const [bx, by, bz] = toCanonical(
          binding.basePositions[i * 3]!,
          binding.basePositions[i * 3 + 1]!,
          binding.basePositions[i * 3 + 2]!,
          binding.upAxis,
        );
        const i0 = binding.boneIndices[i * 2]!;
        const i1 = binding.boneIndices[i * 2 + 1]!;
        const w0 = binding.boneWeights[i * 2]!;
        const w1 = binding.boneWeights[i * 2 + 1]!;
        tmpV.set(bx, by, bz);
        tmpA.copy(tmpV).applyMatrix4(skinMatrices[i0]!);
        tmpB.copy(tmpV).applyMatrix4(skinMatrices[i1]!);
        const cx = tmpA.x * w0 + tmpB.x * w1;
        const cy = tmpA.y * w0 + tmpB.y * w1;
        const cz = tmpA.z * w0 + tmpB.z * w1;
        const [nx, ny, nz] = fromCanonical(cx, cy, cz, binding.upAxis);
        arr[i * 3] = nx;
        arr[i * 3 + 1] = ny;
        arr[i * 3 + 2] = nz;
      }
      posAttr.needsUpdate = true;
    }
  };

  return {
    hasRig: () => true,
    hasMixamoClip: () => activeClip !== null,
    async loadMixamoFile(file: File): Promise<MixamoLoadResult> {
      const buf = await file.arrayBuffer();
      const lowerName = file.name.toLowerCase();
      let sourceClips: AnimationClip[];

      if (lowerName.endsWith('.glb') || lowerName.endsWith('.gltf')) {
        const { GLTFLoader } = await import('three/examples/jsm/loaders/GLTFLoader.js');
        const gltf = await new Promise<{ animations: AnimationClip[] }>((resolve, reject) => {
          new GLTFLoader().parse(buf, '', resolve, reject);
        });
        sourceClips = gltf.animations;
      } else {
        const { FBXLoader } = await import('three/examples/jsm/loaders/FBXLoader.js');
        const parsed = new FBXLoader().parse(buf, '');
        sourceClips = parsed.animations;
      }

      if (sourceClips.length === 0) {
        throw new Error('No animation clips found in file.');
      }

      const rawClip = sourceClips[0]!;
      const remappedTracks = [];
      let matchedBones = 0;
      const seenMatched = new Set<string>();
      for (const track of rawClip.tracks) {
        const mapped = remapMixamoTrackName(track.name, uniqueBones);
        if (!mapped) continue;
        const cloned = track.clone();
        cloned.name = mapped;
        remappedTracks.push(cloned);
        const boneName = mapped.slice(0, mapped.lastIndexOf('.'));
        if (!seenMatched.has(boneName)) {
          seenMatched.add(boneName);
          matchedBones += 1;
        }
      }
      if (remappedTracks.length === 0) {
        throw new Error('No compatible Mixamo/Bip001 bones matched this character skeleton.');
      }

      const nextClip = new THREE.AnimationClip(
        rawClip.name || file.name.replace(/\.(fbx|glb|gltf)$/i, ''),
        rawClip.duration,
        remappedTracks,
      );
      if (mixer) mixer.stopAllAction();
      mixer = new THREE.AnimationMixer(root);
      activeClip = nextClip;
      restoreBindPose();
      mixer.clipAction(nextClip).play();
      return { clipName: nextClip.name, matchedBones };
    },
    step(dt, mode, elapsedSec, jiggleL, jiggleR, hiddenDrawIds) {
      if (mode === 'mixamo' && mixer && activeClip) {
        mixer.update(dt);
      } else {
        restoreBindPose();
        if (mode === 'idle') {
          const breath = Math.sin(elapsedSec * 1.65);
          const sway = Math.sin(elapsedSec * 0.72);
          // Grounded subtle breathing + relaxed shoulders & forearms + soft head movement.
          applyWorldAxisDelta(boneRefs.pelvis, worldZ, sway * 0.015);
          applyWorldAxisDelta(boneRefs.spine, worldX, breath * 0.016);
          applyWorldAxisDelta(boneRefs.spine, worldZ, -sway * 0.018);
          applyWorldAxisDelta(boneRefs.spine1, worldX, breath * 0.02);
          applyWorldAxisDelta(boneRefs.spine2, worldX, breath * 0.015);
          applyWorldAxisDelta(boneRefs.neck, worldX, -breath * 0.012);
          applyWorldAxisDelta(boneRefs.head, worldY, Math.sin(elapsedSec * 0.55) * 0.045);
          applyWorldAxisDelta(boneRefs.head, worldX, Math.sin(elapsedSec * 1.1) * 0.022);
          // Relax arms downward from stiff A-pose with soft breathing sway & slight elbow bend.
          applyWorldAxisDelta(boneRefs.lArm, worldZ, -0.11 - breath * 0.018);
          applyWorldAxisDelta(boneRefs.rArm, worldZ, 0.11 + breath * 0.018);
          applyWorldAxisDelta(boneRefs.lArm, worldX, 0.04 + sway * 0.02);
          applyWorldAxisDelta(boneRefs.rArm, worldX, 0.04 - sway * 0.02);
          applyWorldAxisDelta(boneRefs.lFore, worldX, -0.14);
          applyWorldAxisDelta(boneRefs.rFore, worldX, -0.14);
        } else {
          // Natural full-body walk cycle in world-space axes (hip, knee lift, counter-arm swing, torso twist, head bob).
          const ph = elapsedSec * 4.6;
          const stride = Math.sin(ph);
          const bob = Math.abs(Math.cos(ph)) * modHeight * 0.012;
          if (boneRefs.pelvis) {
            boneRefs.pelvis.position.y += bob;
          }
          applyWorldAxisDelta(boneRefs.pelvis, worldY, stride * 0.085);
          applyWorldAxisDelta(boneRefs.pelvis, worldZ, stride * 0.032);
          // Counter-rotating torso & relaxed slight forward lean.
          applyWorldAxisDelta(boneRefs.spine, worldX, 0.04);
          applyWorldAxisDelta(boneRefs.spine, worldY, -stride * 0.055);
          applyWorldAxisDelta(boneRefs.spine1, worldY, -stride * 0.045);
          // Stabilized head counter-yaw + natural walking nod.
          applyWorldAxisDelta(boneRefs.neck, worldY, stride * 0.04);
          applyWorldAxisDelta(boneRefs.head, worldX, -0.02 + Math.abs(Math.cos(ph)) * 0.03);
          applyWorldAxisDelta(boneRefs.head, worldY, stride * 0.03);
          // Articulated legs: thigh forward/back + knee flexion on swing/lift phase.
          applyWorldAxisDelta(boneRefs.lThigh, worldX, -stride * 0.38);
          applyWorldAxisDelta(boneRefs.rThigh, worldX, stride * 0.38);
          const kneeBendL = Math.max(0, Math.sin(ph - 0.75)) * 0.65;
          const kneeBendR = Math.max(0, Math.sin(ph + Math.PI - 0.75)) * 0.65;
          applyWorldAxisDelta(boneRefs.lCalf, worldX, kneeBendL);
          applyWorldAxisDelta(boneRefs.rCalf, worldX, kneeBendR);
          // Counter-swinging arms + relaxed shoulder drop + natural elbow bend.
          applyWorldAxisDelta(boneRefs.lArm, worldZ, -0.12);
          applyWorldAxisDelta(boneRefs.rArm, worldZ, 0.12);
          applyWorldAxisDelta(boneRefs.lArm, worldX, stride * 0.32);
          applyWorldAxisDelta(boneRefs.rArm, worldX, -stride * 0.32);
          applyWorldAxisDelta(boneRefs.lFore, worldX, -0.22 - Math.max(0, -stride) * 0.24);
          applyWorldAxisDelta(boneRefs.rFore, worldX, -0.22 - Math.max(0, stride) * 0.24);
        }
      }
      applyWorldAxisDelta(boneRefs.breastL, worldX, -jiggleL.y * 6.5);
      applyWorldAxisDelta(boneRefs.breastL, worldZ, jiggleL.z * 2.5);
      applyWorldAxisDelta(boneRefs.breastR, worldX, -jiggleR.y * 6.5);
      applyWorldAxisDelta(boneRefs.breastR, worldZ, -jiggleR.z * 2.5);
      applySkinToMeshes(hiddenDrawIds);
      return true;
    },
    reset() {
      restoreBindPose();
      for (const binding of bindings) {
        const posAttr = binding.geo.getAttribute('position');
        if (!posAttr) continue;
        (posAttr.array as Float32Array).set(binding.basePositions);
        posAttr.needsUpdate = true;
      }
    },
    dispose() {
      if (mixer) {
        mixer.stopAllAction();
        mixer = null;
      }
      activeClip = null;
    },
  };
}
