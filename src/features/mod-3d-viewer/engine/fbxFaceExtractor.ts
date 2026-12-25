import {
  BODY_SUBMESH_RE,
  EXCLUDE_FBX_EFFECT_RE,
  resolveFbxToModTransform,
  toCanonical,
  type Bounds3,
} from './meshMath';
import type { ParsedMeshInput } from './webGpuEngine';

const FACE_SUBMESH_RE = /face|eye|brow/i;

/**
 * Unity/Genshin `.dds` face diffuses (mod overrides & GI-Model-Importer-Assets mirror)
 * are stored vertically flipped relative to AssetStudio `.png` exports that FBX UVs expect.
 */
export function shouldFlipFbxFaceUvV(diffuseRelPath: string | null | undefined): boolean {
  return Boolean(diffuseRelPath && /\.dds$/i.test(diffuseRelPath.trim()));
}

export function computePointsBounds(
  meshes: ReadonlyArray<Pick<ParsedMeshInput, 'positions'>>,
  upAxis: 'y' | 'z' = 'y',
): Bounds3 | null {
  let minX = Infinity;
  let minY = Infinity;
  let minZ = Infinity;
  let maxX = -Infinity;
  let maxY = -Infinity;
  let maxZ = -Infinity;
  for (const mesh of meshes) {
    const pos = mesh.positions;
    for (let i = 0; i < pos.length; i += 3) {
      const [x, y, z] = toCanonical(pos[i]!, pos[i + 1]!, pos[i + 2]!, upAxis);
      if (x < minX) minX = x;
      if (y < minY) minY = y;
      if (z < minZ) minZ = z;
      if (x > maxX) maxX = x;
      if (y > maxY) maxY = y;
      if (z > maxZ) maxZ = z;
    }
  }
  if (!Number.isFinite(minY)) return null;
  return { minX, minY, minZ, maxX, maxY, maxZ, height: maxY - minY };
}

/**
 * Extracts facial submeshes (`Face`, `Face_Eye`, `Brow`) from a Genshin `.fbx` character dump
 * (e.g. `zeroruka/GI-Assets`) using unskinned bind-pose bounds (ignoring posed skeleton offsets
 * and cloak/effect meshes), auto-detects X-axis mirroring vs the mod's head vertices, and snaps
 * to exact 1:1 coordinates when heights match or aligns to the head slice otherwise.
 */
export async function extractFaceMeshesFromFbx(
  fbxBytes: Uint8Array,
  diffuseUrl: string | null,
  characterName: string,
  existingMeshes: readonly ParsedMeshInput[],
  diffuseRelPath: string | null = null,
  upAxis: 'y' | 'z' = 'y',
): Promise<ParsedMeshInput[]> {
  const [{ FBXLoader }, THREE] = await Promise.all([
    import('three/examples/jsm/loaders/FBXLoader.js'),
    import('three'),
  ]);

  const bufferCopy = fbxBytes.slice().buffer;
  const loader = new FBXLoader();
  const root = loader.parse(bufferCopy, '');
  root.updateMatrixWorld(true);

  const allMeshes: Array<{
    name: string;
    mesh: InstanceType<typeof THREE.Mesh>;
  }> = [];
  root.traverse((obj) => {
    if (obj instanceof THREE.Mesh && obj.geometry) {
      const name = obj.name || obj.parent?.name || '';
      if (!EXCLUDE_FBX_EFFECT_RE.test(name)) {
        allMeshes.push({ name, mesh: obj });
      }
    }
  });
  if (allMeshes.length === 0) return [];

  const faceCandidates = allMeshes.filter(({ name }) => FACE_SUBMESH_RE.test(name));
  const selected =
    faceCandidates.length > 0
      ? faceCandidates
      : allMeshes.filter(({ mesh }) => {
          const mats = Array.isArray(mesh.material) ? mesh.material : [mesh.material];
          return mats.some((mat) => FACE_SUBMESH_RE.test(mat?.name ?? ''));
        });
  if (selected.length === 0) return [];

  const bodyMeshes = allMeshes.filter(({ name }) => BODY_SUBMESH_RE.test(name)).map((m) => m.mesh);
  const refMeshes = bodyMeshes.length > 0 ? bodyMeshes : allMeshes.map((m) => m.mesh);
  const modBounds = computePointsBounds(existingMeshes, upAxis);
  const { scaleFactor, flipX, offsetX, offsetY, offsetZ } = resolveFbxToModTransform(
    refMeshes,
    existingMeshes.map((m) => ({ positions: m.positions, upAxis })),
    modBounds,
    THREE,
  );

  const xSign = flipX ? -1 : 1;
  const flipUvV = shouldFlipFbxFaceUvV(diffuseRelPath);
  const result: ParsedMeshInput[] = [];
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
      positions[i * 3] = tempVec.x * scaleFactor * xSign + offsetX;
      positions[i * 3 + 1] = tempVec.y * scaleFactor + offsetY;
      positions[i * 3 + 2] = tempVec.z * scaleFactor + offsetZ;
      if (normals && normAttr) {
        tempVec.fromBufferAttribute(normAttr, i).applyMatrix3(normalMat).normalize();
        normals[i * 3] = tempVec.x * xSign;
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

    if (flipX) {
      for (let t = 0; t + 2 < indices.length; t += 3) {
        const tmp = indices[t + 1];
        indices[t + 1] = indices[t + 2];
        indices[t + 2] = tmp;
      }
    }

    result.push({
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

  return result;
}
