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
import { resolveActiveDrawsWithFallback } from './conditionEval';
import { createTemplateFaceSource, placeFaceMeshes, type FaceSource } from './facePlacement';
import { extractFbxFaceSource } from './fbxFaceExtractor';
import type { HeadAnchorLike } from './headFrame';
import type { Mod3dScenePayload, Mod3dTextureSetUrls, ParsedMeshInput } from './webGpuEngine';
import { isExternalAssetRef, runWithConcurrency } from './webGpuEngineHelpers';

const MAX_ACTIVE_DRAWS = 96;
const MAX_CACHED_SCENES = 4;
const DEFAULT_MAX_TEXTURE_DIM = 2048;
const LOAD_CONCURRENCY = 4;

interface CachedFbxFaceEntry {
  diffuseUrl: string | null;
  source: FaceSource | null;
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
let cacheInvalidationEpoch = 0;

export function invalidateMod3dSceneCache(gameId?: string, folderPath?: string): void {
  cacheInvalidationEpoch += 1;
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
    const relLower = binding.rel_path.toLowerCase();
    const needsOpaqueFaceFix =
      binding.role === 'diffuse' &&
      /(?:face|head)/i.test(relLower) &&
      !/(?:lash|eyestar|effect|tear|shadow)/i.test(relLower);
    if (!isDdsPath(binding.rel_path) && !needsOpaqueFaceFix) {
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
        textureUrlCache.delete(key);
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
        bufferCache.delete(relPath);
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
  options?: { reuseCachedManifest?: boolean },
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

  const startEpoch = cacheInvalidationEpoch;
  const cacheKey = `${gameId}::${folderPath}::${maxTextureDim}`;
  const fallbackThumbUrl = fallbackThumbnailPath ? getFileUrl(fallbackThumbnailPath) : null;
  let ctx = sceneContextCache.get(cacheKey);
  let manifest: Mod3dManifest;

  if (options?.reuseCachedManifest && ctx) {
    manifest = ctx.manifest;
  } else {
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
  }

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
    if (startEpoch === cacheInvalidationEpoch) {
      rememberContext(cacheKey, ctx);
    }
  } else if (startEpoch === cacheInvalidationEpoch) {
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

  const { activeDraws, resolvedToggles } = resolveActiveDrawsWithFallback(
    ctx.manifest.draws,
    ctx.manifest.toggles ?? [],
    activeToggleVars,
  );
  if (activeDraws.length > MAX_ACTIVE_DRAWS) {
    warnings.push(`Showing first ${MAX_ACTIVE_DRAWS} of ${activeDraws.length} active mesh draws.`);
  }

  const pendingDraws: Mod3dMeshDraw[] = activeDraws
    .slice(0, MAX_ACTIVE_DRAWS)
    .filter((draw) => !ctx.decodedMeshCache.has(draw.id));

  await runWithConcurrency(pendingDraws, LOAD_CONCURRENCY, async (draw) => {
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
    const isComponentBased =
      ctx.manifest.profile_id === 'generic_unlit' || ctx.manifest.profile_id === 'wwmi_normal_data';
    // On component-based games (EFMI/WWMI), untextured tiny eye-catchlight / lash-shadow
    // overlay components (<= 1200 indices) would otherwise render as solid opaque blindfolds
    // across the character's eyes; skip them and never borrow another component's diffuse.
    const hasOwnDiffuse = draw.textures.some((t) => t.role === 'diffuse');
    if (isComponentBased && !hasOwnDiffuse && decoded.slice.indices.length <= 1200) {
      ctx.decodedMeshCache.set(draw.id, null);
      return;
    }
    const drawTextures =
      draw.textures.length > 0
        ? await resolveTextureSet(
            draw.textures,
            isComponentBased ? null : ctx.globalTextures.diffuseUrl,
          )
        : isComponentBased
          ? {
              diffuseUrl: null,
              diffuseRelPath: null,
              normalMapUrl: null,
              normalMapRelPath: null,
              lightMapUrl: null,
              lightMapRelPath: null,
              emissionMapUrl: null,
            }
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

  // Preserve manifest order across all decoded draws so toggling back is instantaneous,
  // while strictly filtering alignment & BVH cavity queries to ACTIVE draws only (no inactive-branch leak!).
  const rawMeshes: ParsedMeshInput[] = [];
  for (const draw of ctx.manifest.draws) {
    const cachedMesh = ctx.decodedMeshCache.get(draw.id);
    if (cachedMesh) {
      rawMeshes.push(cachedMesh);
    }
  }
  const isTemplateFaceId = (id?: string): boolean =>
    Boolean(
      id &&
      (id.startsWith('baseasset-zzmi-template-') || id.startsWith('baseasset-efmi-template-')),
    );
  const activeDrawIdSet = new Set(activeDraws.map((d) => d.id));
  const activeBodyMeshes = rawMeshes.filter(
    (m) => Boolean(m.id && activeDrawIdSet.has(m.id)) && !isTemplateFaceId(m.id),
  );

  // Place reusable ZZMI / EFMI template face meshes (`baseasset-*-template-*`) via the single
  // FacePlacer deep module anchored on Rust's authoritative `head_anchor` + active draws.
  const upAxis = ctx.manifest.up_axis === 'z' ? 'z' : 'y';
  const headAnchor: HeadAnchorLike | null = ctx.manifest.head_anchor ?? null;
  const templateFaceMeshes = rawMeshes.filter((m) => isTemplateFaceId(m.id));
  const alignedTemplateMap = new Map<string, ParsedMeshInput>();
  if (templateFaceMeshes.length > 0 && activeBodyMeshes.length > 0) {
    const templateSource = createTemplateFaceSource(templateFaceMeshes, upAxis);
    if (templateSource) {
      const THREE = await import('three');
      const placed = placeFaceMeshes(templateSource, headAnchor, activeBodyMeshes, upAxis, THREE);
      placed.meshes.forEach((m, idx) => {
        const id = templateFaceMeshes[idx]?.id;
        if (id) alignedTemplateMap.set(id, m);
      });
    }
  }
  const meshes: ParsedMeshInput[] = rawMeshes.map(
    (m) => (m.id ? alignedTemplateMap.get(m.id) : undefined) ?? m,
  );

  // Optional GIMI FBX face fill (e.g. zeroruka/GI-Assets): parse skeleton + face submeshes once
  // into `fbxFaceCache`, then run sub-2ms `placeFaceMeshes` against strictly active draws.
  const fallbackFbx = ctx.manifest.fallback_face_fbx;
  if (fallbackFbx) {
    const fbxSourceCacheKey = `${fallbackFbx.fbx_rel_path}|${fallbackFbx.diffuse_rel_path ?? ''}|${maxTextureDim}`;
    let cachedFbx = ctx.fbxFaceCache.get(fbxSourceCacheKey);
    if (!cachedFbx) {
      try {
        const fbxBytes = await fetchBuffer(fallbackFbx.fbx_rel_path);
        if (!fbxBytes || fbxBytes.byteLength === 0) {
          warnings.push(`FBX face fill skipped: empty buffer (${fallbackFbx.fbx_rel_path})`);
          cachedFbx = { diffuseUrl: null, source: null };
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
          const source = await extractFbxFaceSource(
            fbxBytes,
            diffuseUrl,
            fallbackFbx.character_name,
            fallbackFbx.diffuse_rel_path ?? null,
          );
          cachedFbx = { diffuseUrl, source };
          ctx.fbxFaceCache.set(fbxSourceCacheKey, cachedFbx);
        }
      } catch (err) {
        warnings.push(`FBX face fill skipped: ${formatAppError(err)}`);
        cachedFbx = { diffuseUrl: null, source: null };
      }
    }
    if (!cachedFbx.source || cachedFbx.source.meshes.length === 0) {
      warnings.push(
        `FBX face fill skipped: no face submeshes found in ${fallbackFbx.fbx_rel_path}`,
      );
    } else {
      const THREE = await import('three');
      const placed = placeFaceMeshes(cachedFbx.source, headAnchor, activeBodyMeshes, upAxis, THREE);
      meshes.push(...placed.meshes);
    }
  }

  let faceSource: Mod3dScenePayload['faceSource'] = 'none';
  for (const mesh of meshes) {
    if (!/face/i.test(mesh.label ?? mesh.id ?? '')) continue;
    if (mesh.id?.startsWith('fbx-face-fill-')) {
      faceSource = 'fbx';
      break;
    }
    if (isExternalAssetRef(mesh.vertexBufferRelPath)) {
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
    toggles: resolvedToggles,
    hasEmissionMap: ctx.manifest.has_emission_map,
    hasFaceOrTextureOverrideOnly:
      ctx.manifest.draws.length === 0 && ctx.manifest.textures.length > 0,
    faceSource,
    fallbackFaceFbxPath: fallbackFbx?.fbx_rel_path ?? null,
    lightMapUrl: ctx.globalTextures.lightMapUrl,
    normalMapUrl: ctx.globalTextures.normalMapUrl,
    emissionMapUrl: ctx.globalTextures.emissionMapUrl,
    upAxis,
    reconstructNormalZ: ctx.manifest.reconstruct_normal_z,
    entityKind: ctx.manifest.mod_profile?.entity_kind ?? null,
    headAnchor,
  };

  return {
    payload,
    warnings,
    fingerprint: ctx.manifest.fingerprint,
  };
}
