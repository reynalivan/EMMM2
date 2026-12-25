import {
  commands,
  type Mod3dManifest,
  type Mod3dMeshDraw,
  type Mod3dTextureBinding,
  type Mod3dTextureRole,
} from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { getFileUrl } from '@/shared/lib/utils';
import { decodeBase64ToBytes, decodeDrawSliceDetailed } from './bufferDecoder';
import { buildDefaultToggleVars, evaluateDrawCondition } from './conditionEval';
import { computePointsBounds, extractFaceMeshesFromFbx } from './fbxFaceExtractor';
import type { Mod3dScenePayload, Mod3dTextureSetUrls, ParsedMeshInput } from './webGpuEngine';

const MAX_ACTIVE_DRAWS = 96;
const MAX_CACHED_SCENES = 4;
const DEFAULT_MAX_TEXTURE_DIM = 2048;
const LOAD_CONCURRENCY = 4;

interface CachedFbxFaceEntry {
  diffuseUrl: string | null;
  fbxMeshes: ParsedMeshInput[];
}

interface LoadedModContext {
  fingerprint: string;
  manifest: Mod3dManifest;
  bufferCache: Map<string, Promise<Uint8Array | null>>;
  textureUrlCache: Map<string, Promise<string | null>>;
  warnedTextureKeys: Set<string>;
  decodedMeshCache: Map<string, ParsedMeshInput | null>;
  fbxFaceCache: Map<string, CachedFbxFaceEntry>;
  globalTextures: Mod3dTextureSetUrls;
  baseWarnings: string[];
}

const sceneContextCache = new Map<string, LoadedModContext>();

/**
 * Invalidates cached 3D scene manifests/buffers.
 * When both `gameId` and `folderPath` are provided, only matching entries are removed.
 * Otherwise, the entire cache is cleared.
 */
export function invalidateMod3dSceneCache(gameId?: string, folderPath?: string): void {
  if (!gameId && !folderPath) {
    sceneContextCache.clear();
    return;
  }
  const prefix = gameId && folderPath ? `${gameId}::${folderPath}::` : gameId ? `${gameId}::` : '';
  for (const key of Array.from(sceneContextCache.keys())) {
    if (prefix ? key.startsWith(prefix) : folderPath ? key.includes(`::${folderPath}::`) : false) {
      sceneContextCache.delete(key);
    }
  }
}

function rememberContext(cacheKey: string, ctx: LoadedModContext): void {
  if (sceneContextCache.has(cacheKey)) {
    sceneContextCache.delete(cacheKey);
  }
  sceneContextCache.set(cacheKey, ctx);
  while (sceneContextCache.size > MAX_CACHED_SCENES) {
    const oldestKey = sceneContextCache.keys().next().value;
    if (oldestKey === undefined) break;
    sceneContextCache.delete(oldestKey);
  }
}

async function mapWithConcurrency<T, R>(
  items: readonly T[],
  limit: number,
  worker: (item: T) => Promise<R>,
): Promise<R[]> {
  if (items.length === 0) return [];
  const results = new Array<R>(items.length);
  let nextIndex = 0;
  const runWorker = async () => {
    while (nextIndex < items.length) {
      const idx = nextIndex;
      nextIndex += 1;
      results[idx] = await worker(items[idx]);
    }
  };
  const workers = Array.from({ length: Math.min(limit, items.length) }, () => runWorker());
  await Promise.all(workers);
  return results;
}

function isDdsPath(relPath: string): boolean {
  return relPath.toLowerCase().endsWith('.dds');
}

function findRoleBinding(
  textures: Mod3dTextureBinding[],
  role: Mod3dTextureRole,
): Mod3dTextureBinding | null {
  return textures.find((item) => item.role === role) ?? null;
}

function makeTextureResolver(
  gameId: string,
  folderPath: string,
  maxTextureDim: number,
  textureUrlCache: Map<string, Promise<string | null>>,
  warnedTextureKeys: Set<string>,
  warnings: string[],
) {
  const resolveTextureUrl = (binding: Mod3dTextureBinding | null): Promise<string | null> => {
    if (!binding) return Promise.resolve(null);
    if (!isDdsPath(binding.rel_path)) {
      return Promise.resolve(getFileUrl(binding.abs_path));
    }
    const fixZeroAlpha = binding.role === 'diffuse';
    const key = `${binding.rel_path}|${maxTextureDim}|${fixZeroAlpha ? 1 : 0}`;
    const existing = textureUrlCache.get(key);
    if (existing) return existing;

    const promise = commands
      .resolveMod3dTexturePreviewCmd(
        gameId,
        folderPath,
        binding.rel_path,
        maxTextureDim,
        fixZeroAlpha,
      )
      .then((resolvedPath) => getFileUrl(resolvedPath))
      .catch((error: unknown) => {
        if (!warnedTextureKeys.has(key)) {
          warnedTextureKeys.add(key);
          warnings.push(`DDS texture skipped (${binding.rel_path}): ${formatAppError(error)}`);
        }
        return null;
      });
    textureUrlCache.set(key, promise);
    return promise;
  };

  return async (
    textures: Mod3dTextureBinding[],
    fallbackDiffuseUrl: string | null,
  ): Promise<Mod3dTextureSetUrls> => {
    const diffuseBinding = findRoleBinding(textures, 'diffuse');
    const lightMapBinding = findRoleBinding(textures, 'light_map');
    const normalBinding =
      findRoleBinding(textures, 'normal_map') ?? findRoleBinding(textures, 'normal_data');
    const [diffuseUrl, normalUrl, lightMapUrl, emissionMapUrl] = await Promise.all([
      resolveTextureUrl(diffuseBinding),
      resolveTextureUrl(normalBinding),
      resolveTextureUrl(lightMapBinding),
      resolveTextureUrl(findRoleBinding(textures, 'emission_map')),
    ]);
    return {
      diffuseUrl: diffuseUrl ?? fallbackDiffuseUrl,
      diffuseRelPath: diffuseBinding?.rel_path ?? null,
      normalMapUrl: normalUrl,
      normalMapRelPath: normalBinding?.rel_path ?? null,
      lightMapUrl,
      lightMapRelPath: lightMapBinding?.rel_path ?? null,
      emissionMapUrl,
    };
  };
}

function makeBufferFetcher(
  gameId: string,
  folderPath: string,
  bufferCache: Map<string, Promise<Uint8Array | null>>,
  warnings: string[],
) {
  return (relPath: string): Promise<Uint8Array | null> => {
    const existing = bufferCache.get(relPath);
    if (existing) return existing;
    const promise = commands
      .readMod3dBufferBase64Cmd(gameId, folderPath, relPath)
      .then((encoded) => decodeBase64ToBytes(encoded))
      .catch((error: unknown) => {
        console.warn('Could not read 3D buffer slice:', relPath, error);
        warnings.push(`Could not read buffer ${relPath}: ${formatAppError(error)}`);
        return null;
      });
    bufferCache.set(relPath, promise);
    return promise;
  };
}

/**
 * Loads a mod's 3D manifest, lazily decodes only currently active toggle branch draws
 * (plus any previously cached branches for instant toggle switching), and resolves
 * browser-safe preview textures through typed Specta IPC with bounded concurrency.
 */
export async function loadMod3dScene(
  gameId: string,
  folderPath: string,
  title: string,
  fallbackThumbnailPath: string | null,
  fallbackProfileId: Mod3dScenePayload['profileId'],
  maxTextureDim = DEFAULT_MAX_TEXTURE_DIM,
  activeToggleVars?: Readonly<Record<string, number>>,
): Promise<{ payload: Mod3dScenePayload; warnings: string[]; fingerprint: string | null }> {
  const fallbackPayload: Mod3dScenePayload = {
    title,
    profileId: fallbackProfileId,
    previewTextureUrl: fallbackThumbnailPath ? getFileUrl(fallbackThumbnailPath) : null,
    meshes: [],
    toggles: [],
    hasEmissionMap: false,
    hasFaceOrTextureOverrideOnly: false,
    lightMapUrl: null,
    normalMapUrl: null,
    emissionMapUrl: null,
  };

  let manifest: Mod3dManifest;
  try {
    manifest = await commands.resolveMod3dManifestCmd(gameId, folderPath);
  } catch (error) {
    console.warn('Could not read 3D manifest for mod folder:', error);
    return {
      payload: fallbackPayload,
      warnings: ['Could not read 3D manifest for this mod folder.'],
      fingerprint: null,
    };
  }

  const cacheKey = `${gameId}::${folderPath}::${maxTextureDim}`;
  const fallbackThumbUrl = fallbackThumbnailPath ? getFileUrl(fallbackThumbnailPath) : null;
  let ctx = sceneContextCache.get(cacheKey);

  if (!ctx || ctx.fingerprint !== manifest.fingerprint) {
    const baseWarnings = [...manifest.warnings];
    const bufferCache = new Map<string, Promise<Uint8Array | null>>();
    const textureUrlCache = new Map<string, Promise<string | null>>();
    const warnedTextureKeys = new Set<string>();
    const resolveTextureSet = makeTextureResolver(
      gameId,
      folderPath,
      maxTextureDim,
      textureUrlCache,
      warnedTextureKeys,
      baseWarnings,
    );
    const globalTextures = await resolveTextureSet(manifest.textures, fallbackThumbUrl);
    ctx = {
      fingerprint: manifest.fingerprint,
      manifest,
      bufferCache,
      textureUrlCache,
      warnedTextureKeys,
      decodedMeshCache: new Map<string, ParsedMeshInput | null>(),
      fbxFaceCache: new Map<string, CachedFbxFaceEntry>(),
      globalTextures,
      baseWarnings,
    };
    rememberContext(cacheKey, ctx);
  } else {
    rememberContext(cacheKey, ctx);
  }

  const warnings = [...ctx.baseWarnings];
  const resolveTextureSet = makeTextureResolver(
    gameId,
    folderPath,
    maxTextureDim,
    ctx.textureUrlCache,
    ctx.warnedTextureKeys,
    warnings,
  );
  const fetchBuffer = makeBufferFetcher(gameId, folderPath, ctx.bufferCache, warnings);

  const effectiveVars = activeToggleVars ?? buildDefaultToggleVars(ctx.manifest.toggles);
  const activeDraws = ctx.manifest.draws.filter((draw) =>
    evaluateDrawCondition(draw.condition, effectiveVars),
  );
  if (activeDraws.length > MAX_ACTIVE_DRAWS) {
    warnings.push(`Showing first ${MAX_ACTIVE_DRAWS} of ${activeDraws.length} active mesh draws.`);
  }

  const pendingDraws: Mod3dMeshDraw[] = activeDraws
    .slice(0, MAX_ACTIVE_DRAWS)
    .filter((draw) => !ctx.decodedMeshCache.has(draw.id));

  await mapWithConcurrency(pendingDraws, LOAD_CONCURRENCY, async (draw) => {
    if (!draw.vertex_buffer || !draw.index_buffer) {
      ctx.decodedMeshCache.set(draw.id, null);
      return;
    }
    const [vbBytes, ibBytes, tcBytes] = await Promise.all([
      fetchBuffer(draw.vertex_buffer.rel_path),
      fetchBuffer(draw.index_buffer.rel_path),
      draw.texcoord_buffer ? fetchBuffer(draw.texcoord_buffer.rel_path) : Promise.resolve(null),
    ]);
    if (!vbBytes || !ibBytes) {
      ctx.decodedMeshCache.set(draw.id, null);
      return;
    }
    const decoded = decodeDrawSliceDetailed({
      vbBytes,
      vbStride: draw.vertex_buffer.stride,
      ibBytes,
      ibFormat: draw.index_buffer.format,
      tcBytes,
      tcStride: draw.texcoord_buffer?.stride,
      startIndex: draw.start_index,
      indexCount: draw.is_auto_draw ? null : draw.index_count,
      baseVertex: draw.base_vertex,
    });
    if (!decoded.slice) {
      warnings.push(
        `Skipped ${draw.section_name}: ${decoded.reason ?? 'unsupported buffer layout'}`,
      );
      ctx.decodedMeshCache.set(draw.id, null);
      return;
    }
    const drawTextures =
      draw.textures.length > 0
        ? await resolveTextureSet(draw.textures, ctx.globalTextures.diffuseUrl)
        : ctx.globalTextures;
    ctx.decodedMeshCache.set(draw.id, {
      ...decoded.slice,
      id: draw.id,
      label: draw.section_name.replace(/^TextureOverride/i, '') || draw.section_name,
      vertexBufferRelPath: draw.vertex_buffer.rel_path,
      condition: draw.condition,
      textures: drawTextures,
    });
  });

  // Preserve manifest order across all decoded draws so toggling back is instantaneous.
  const meshes: ParsedMeshInput[] = [];
  for (const draw of ctx.manifest.draws) {
    const cachedMesh = ctx.decodedMeshCache.get(draw.id);
    if (cachedMesh) {
      meshes.push(cachedMesh);
    }
  }

  // Optional GIMI FBX face fill (e.g. zeroruka/GI-Assets) extracted in-browser via FBXLoader.
  const upAxis = ctx.manifest.up_axis === 'z' ? 'z' : 'y';
  const fallbackFbx = ctx.manifest.fallback_face_fbx;
  if (fallbackFbx) {
    const bounds = computePointsBounds(meshes, upAxis);
    const meshesBoundsKey = bounds
      ? `${bounds.minX.toFixed(5)},${bounds.minY.toFixed(5)},${bounds.minZ.toFixed(5)},${bounds.maxX.toFixed(5)},${bounds.maxY.toFixed(5)},${bounds.maxZ.toFixed(5)}`
      : 'empty';
    const fbxCacheKey = `${fallbackFbx.fbx_rel_path}|${fallbackFbx.diffuse_rel_path ?? ''}|${maxTextureDim}|${meshesBoundsKey}`;
    const cachedFbx = ctx.fbxFaceCache.get(fbxCacheKey);
    if (cachedFbx) {
      if (cachedFbx.fbxMeshes.length === 0) {
        warnings.push(
          `FBX face fill skipped: no face submeshes found in ${fallbackFbx.fbx_rel_path}`,
        );
      } else {
        meshes.push(...cachedFbx.fbxMeshes);
      }
    } else {
      try {
        const fbxBytes = await fetchBuffer(fallbackFbx.fbx_rel_path);
        if (!fbxBytes || fbxBytes.byteLength === 0) {
          warnings.push(`FBX face fill skipped: empty buffer (${fallbackFbx.fbx_rel_path})`);
        } else {
          let diffuseUrl: string | null = null;
          if (fallbackFbx.diffuse_rel_path) {
            try {
              const resolvedDiffuse = await commands.resolveMod3dTexturePreviewCmd(
                gameId,
                folderPath,
                fallbackFbx.diffuse_rel_path,
                maxTextureDim,
                true,
              );
              diffuseUrl = getFileUrl(resolvedDiffuse);
            } catch (texErr) {
              warnings.push(`FBX face texture skipped: ${formatAppError(texErr)}`);
            }
          }
          const fbxMeshes = await extractFaceMeshesFromFbx(
            fbxBytes,
            diffuseUrl,
            fallbackFbx.character_name,
            meshes,
            fallbackFbx.diffuse_rel_path ?? null,
            upAxis,
          );
          ctx.fbxFaceCache.set(fbxCacheKey, { diffuseUrl, fbxMeshes });
          if (fbxMeshes.length === 0) {
            warnings.push(
              `FBX face fill skipped: no face submeshes found in ${fallbackFbx.fbx_rel_path}`,
            );
          } else {
            meshes.push(...fbxMeshes);
          }
        }
      } catch (err) {
        warnings.push(`FBX face fill skipped: ${formatAppError(err)}`);
      }
    }
  }

  let faceSource: Mod3dScenePayload['faceSource'] = 'none';
  for (const mesh of meshes) {
    if (!/face/i.test(mesh.label ?? mesh.id ?? '')) continue;
    if (mesh.id?.startsWith('fbx-face-fill-')) {
      faceSource = 'fbx';
      break;
    }
    const vbLower = (mesh.vertexBufferRelPath ?? '').toLowerCase();
    if (
      vbLower.startsWith('baseasset::') ||
      vbLower.startsWith('cachedbaseasset::') ||
      vbLower.startsWith('crossmod::')
    ) {
      faceSource = 'base_asset';
    } else if (faceSource === 'none') {
      faceSource = 'mod';
    }
  }

  const payload: Mod3dScenePayload = {
    title,
    profileId: ctx.manifest.profile_id,
    previewTextureUrl: ctx.globalTextures.diffuseUrl,
    meshes,
    toggles: ctx.manifest.toggles,
    hasEmissionMap: ctx.manifest.has_emission_map,
    hasFaceOrTextureOverrideOnly:
      ctx.manifest.draws.length === 0 && ctx.manifest.textures.length > 0,
    faceSource,
    fallbackFaceFbxPath: fallbackFbx?.fbx_rel_path ?? null,
    hasVertexColors: meshes.some((mesh) => Boolean(mesh.colors)),
    lightMapUrl: ctx.globalTextures.lightMapUrl,
    normalMapUrl: ctx.globalTextures.normalMapUrl,
    emissionMapUrl: ctx.globalTextures.emissionMapUrl,
    upAxis,
    reconstructNormalZ: ctx.manifest.reconstruct_normal_z,
  };

  return {
    payload,
    warnings,
    fingerprint: ctx.manifest.fingerprint,
  };
}
