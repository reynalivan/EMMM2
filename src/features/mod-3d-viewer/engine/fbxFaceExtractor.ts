import type * as ThreeTypes from 'three';
import type { FaceSource } from './facePlacement';
import {
  BODY_SUBMESH_RE,
  EXCLUDE_FBX_EFFECT_RE,
  collectSampledFbxPoints,
  computeBindPoseBounds,
  computeCanonicalAabb,
  estimateAnatomicalNeckAnchor,
  sampleFbxHeadPoints,
} from './meshMath';
import type { ParsedMeshInput } from './webGpuEngineTypes';

const FACE_SUBMESH_RE = /face|eye|brow/i;
const EXCLUDE_FACE_OVERLAY_RE = /eyestar|eyelight|highlight|blush|tear|shadow/i;
const NECK_BONE_RE = /(?:bip001[\s_:-]*neck|(^|[/:_\s-])neck)$/i;
const HEAD_BONE_RE = /(?:bip001[\s_:-]*head|(^|[/:_\s-])head)$/i;
const EXCLUDE_HEAD_NUB_RE = /nub|end|top|hair|ear|hat/i;
const CLAVICLE_L_RE = /bip001[\s_:-]*l[\s_:-]*clavicle/i;
const CLAVICLE_R_RE = /bip001[\s_:-]*r[\s_:-]*clavicle/i;

/**
 * Unity/Genshin `.dds` face diffuses (mod overrides & GI-Model-Importer-Assets mirror)
 * are stored vertically flipped relative to AssetStudio `.png` exports that FBX UVs expect.
 */
export function shouldFlipFbxFaceUvV(diffuseRelPath: string | null | undefined): boolean {
  return Boolean(diffuseRelPath && /\.dds$/i.test(diffuseRelPath.trim()));
}

function readSkeletonRigJoints(
  root: ThreeTypes.Object3D,
  unitScale: number,
  THREE: typeof ThreeTypes,
): {
  neckPos: [number, number, number] | null;
  headPos: [number, number, number] | null;
  clavicleSpan: number | null;
} {
  let neckPos: [number, number, number] | null = null;
  let headPos: [number, number, number] | null = null;
  let clavL: ThreeTypes.Vector3 | null = null;
  let clavR: ThreeTypes.Vector3 | null = null;
  const tmp = new THREE.Vector3();

  root.traverse((obj) => {
    const isBone = (obj as { isBone?: boolean }).isBone === true || obj.type === 'Bone';
    if (!isBone) return;
    const name = obj.name || '';
    if (!name) return;

    if (!neckPos && NECK_BONE_RE.test(name)) {
      obj.getWorldPosition(tmp);
      if (Number.isFinite(tmp.x) && Number.isFinite(tmp.y) && Number.isFinite(tmp.z)) {
        neckPos = [tmp.x * unitScale, tmp.y * unitScale, tmp.z * unitScale];
      }
      return;
    }
    if (!headPos && HEAD_BONE_RE.test(name) && !EXCLUDE_HEAD_NUB_RE.test(name)) {
      obj.getWorldPosition(tmp);
      if (Number.isFinite(tmp.x) && Number.isFinite(tmp.y) && Number.isFinite(tmp.z)) {
        headPos = [tmp.x * unitScale, tmp.y * unitScale, tmp.z * unitScale];
      }
      return;
    }
    if (!clavL && CLAVICLE_L_RE.test(name)) {
      clavL = obj.getWorldPosition(new THREE.Vector3()).multiplyScalar(unitScale);
      return;
    }
    if (!clavR && CLAVICLE_R_RE.test(name)) {
      clavR = obj.getWorldPosition(new THREE.Vector3()).multiplyScalar(unitScale);
    }
  });

  const clavicleSpan =
    clavL && clavR ? (clavL as ThreeTypes.Vector3).distanceTo(clavR as ThreeTypes.Vector3) : null;
  return { neckPos, headPos, clavicleSpan };
}

/**
 * Pure `FbxFaceSource` adapter: parses a Genshin `.fbx` character dump (`zeroruka/GI-Assets`),
 * extracts bind-pose `Face`/`Face_Eye`/`Brow` submeshes in canonical Y-up meters, and reads
 * millimeter-exact, hat-immune bind-pose skeleton joints (`Bip001_Neck`, `Bip001_Head`,
 * `Bip001_L/R_Clavicle`). Zero alignment or BVH logic lives here — callers pass the returned
 * `FaceSource` directly into `placeFaceMeshes`.
 */
export async function extractFbxFaceSource(
  fbxBytes: Uint8Array,
  diffuseUrl: string | null,
  characterName: string,
  diffuseRelPath: string | null = null,
): Promise<FaceSource | null> {
  const [{ FBXLoader }, THREE] = await Promise.all([
    import('three/examples/jsm/loaders/FBXLoader.js'),
    import('three'),
  ]);

  const bufferCopy = fbxBytes.slice().buffer;
  const loader = new FBXLoader();
  const root = loader.parse(bufferCopy, '');
  root.updateMatrixWorld(true);

  const allMeshes: Array<{ name: string; mesh: InstanceType<typeof THREE.Mesh> }> = [];
  root.traverse((obj) => {
    if (obj instanceof THREE.Mesh && obj.geometry) {
      const name = obj.name || obj.parent?.name || '';
      if (!EXCLUDE_FBX_EFFECT_RE.test(name)) {
        allMeshes.push({ name, mesh: obj });
      }
    }
  });
  if (allMeshes.length === 0) return null;

  const faceCandidates = allMeshes.filter(
    ({ name }) => FACE_SUBMESH_RE.test(name) && !EXCLUDE_FACE_OVERLAY_RE.test(name),
  );
  const selected =
    faceCandidates.length > 0
      ? faceCandidates
      : allMeshes.filter(({ name, mesh }) => {
          if (EXCLUDE_FACE_OVERLAY_RE.test(name)) return false;
          const mats = Array.isArray(mesh.material) ? mesh.material : [mesh.material];
          return mats.some((mat) => FACE_SUBMESH_RE.test(mat?.name ?? ''));
        });
  if (selected.length === 0) return null;

  const bodyMeshes = allMeshes.filter(({ name }) => BODY_SUBMESH_RE.test(name)).map((m) => m.mesh);
  const refMeshes = bodyMeshes.length > 0 ? bodyMeshes : allMeshes.map((m) => m.mesh);
  const rawRefBounds = computeBindPoseBounds(refMeshes, THREE);
  const unitScale = rawRefBounds && rawRefBounds.height > 20 ? 0.01 : 1;

  const flipUvV = shouldFlipFbxFaceUvV(diffuseRelPath);
  const faceMeshes: ParsedMeshInput[] = [];
  const tempVec = new THREE.Vector3();
  const normalMat = new THREE.Matrix3();

  selected.forEach(({ name, mesh }, idx) => {
    const geo = mesh.geometry;
    const posAttr = geo.getAttribute('position');
    if (!posAttr || posAttr.count < 3) return;

    const normAttr = geo.getAttribute('normal');
    const uvAttr = geo.getAttribute('uv');
    const idxAttr = geo.getIndex();

    const positions = new Float32Array(posAttr.count * 3);
    const normals = normAttr ? new Float32Array(posAttr.count * 3) : null;
    const uvs = uvAttr ? new Float32Array(posAttr.count * 2) : null;

    normalMat.getNormalMatrix(mesh.matrixWorld);
    for (let i = 0; i < posAttr.count; i += 1) {
      tempVec.fromBufferAttribute(posAttr, i).applyMatrix4(mesh.matrixWorld);
      positions[i * 3] = tempVec.x * unitScale;
      positions[i * 3 + 1] = tempVec.y * unitScale;
      positions[i * 3 + 2] = tempVec.z * unitScale;
      if (normals && normAttr) {
        tempVec.fromBufferAttribute(normAttr, i).applyMatrix3(normalMat).normalize();
        normals[i * 3] = tempVec.x;
        normals[i * 3 + 1] = tempVec.y;
        normals[i * 3 + 2] = tempVec.z;
      }
      if (uvs && uvAttr) {
        uvs[i * 2] = uvAttr.getX(i);
        uvs[i * 2 + 1] = flipUvV ? 1 - uvAttr.getY(i) : uvAttr.getY(i);
      }
    }

    const indices = idxAttr
      ? new Uint32Array(idxAttr.array)
      : Uint32Array.from({ length: posAttr.count }, (_, i) => i);

    faceMeshes.push({
      id: `fbx-face-fill-${characterName}-${idx}`,
      label: name || `${characterName}Face`,
      positions,
      normals,
      uvs,
      indices,
      textures: diffuseUrl
        ? {
            diffuseUrl,
            diffuseRelPath: diffuseRelPath ?? null,
            lightMapUrl: null,
            normalMapUrl: null,
            emissionMapUrl: null,
          }
        : undefined,
    });
  });

  if (faceMeshes.length === 0) return null;
  const faceBounds = computeCanonicalAabb(faceMeshes, 'y');
  if (!faceBounds || faceBounds.height < 0.04) return null;

  // Read exact hat-immune bind-pose skeleton bones (`Bip001_Neck`, `Bip001_Head`, clavicles).
  const joints = readSkeletonRigJoints(root, unitScale, THREE);
  const validBoneNeck =
    joints.neckPos !== null &&
    joints.neckPos[1] > 0.3 &&
    joints.neckPos[1] < faceBounds.maxY &&
    faceBounds.minY - joints.neckPos[1] >= -0.06 &&
    faceBounds.minY - joints.neckPos[1] <= 0.14;

  let neckPos: readonly [number, number, number];
  let hasSkeletonBones = false;
  if (validBoneNeck && joints.neckPos) {
    neckPos = joints.neckPos;
    hasSkeletonBones = true;
  } else {
    // Fallback ONLY when an FBX dump lacks skeleton bones: estimate neck from FBX body mesh.
    const scaledRefBounds = rawRefBounds
      ? {
          minX: rawRefBounds.minX * unitScale,
          minY: rawRefBounds.minY * unitScale,
          minZ: rawRefBounds.minZ * unitScale,
          maxX: rawRefBounds.maxX * unitScale,
          maxY: rawRefBounds.maxY * unitScale,
          maxZ: rawRefBounds.maxZ * unitScale,
          height: rawRefBounds.height * unitScale,
        }
      : faceBounds;
    const est = estimateAnatomicalNeckAnchor(
      collectSampledFbxPoints(refMeshes, unitScale, THREE),
      scaledRefBounds,
    );
    neckPos = est
      ? [est.centerX, est.neckY, est.centerZ]
      : [
          (faceBounds.minX + faceBounds.maxX) * 0.5,
          faceBounds.minY - 0.04,
          (faceBounds.minZ + faceBounds.maxZ) * 0.5 - 0.015,
        ];
  }

  const headPos: readonly [number, number, number] =
    joints.headPos && joints.headPos[1] >= neckPos[1] && joints.headPos[1] <= faceBounds.maxY + 0.05
      ? joints.headPos
      : [
          (faceBounds.minX + faceBounds.maxX) * 0.5,
          (faceBounds.minY + faceBounds.maxY) * 0.5,
          (faceBounds.minZ + faceBounds.maxZ) * 0.5,
        ];

  const mirrorProbePoints = rawRefBounds
    ? sampleFbxHeadPoints(refMeshes, rawRefBounds, unitScale, THREE)
    : [];

  return {
    kind: 'fbx',
    meshes: faceMeshes,
    rigAnchor: {
      neckPos,
      headPos,
      footY: rawRefBounds ? Math.max(0, rawRefBounds.minY * unitScale) : 0,
      clavicleSpan: joints.clavicleSpan,
      faceBounds,
      mirrorProbePoints,
      hasSkeletonBones,
    },
  };
}
