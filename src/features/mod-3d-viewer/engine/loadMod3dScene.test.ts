import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { Mod3dManifest } from '@/shared/api/tauri/bindings';
import { invalidateMod3dSceneCache, loadMod3dScene } from './loadMod3dScene';

const { mockResolveManifest, mockReadBuffer, mockResolveTexture } = vi.hoisted(() => ({
  mockResolveManifest: vi.fn(),
  mockReadBuffer: vi.fn(),
  mockResolveTexture: vi.fn(),
}));

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    resolveMod3dManifestCmd: mockResolveManifest,
    readMod3dBufferBase64Cmd: mockReadBuffer,
    resolveMod3dTexturePreviewCmd: mockResolveTexture,
  },
}));

vi.mock('@/shared/lib/utils', () => ({
  getFileUrl: (path: string) => `asset://local/${path}`,
}));

function encodeBytesBase64(bytes: Uint8Array): string {
  let binary = '';
  for (let i = 0; i < bytes.length; i += 1) {
    binary += String.fromCharCode(bytes[i]!);
  }
  return btoa(binary);
}

function makeSimpleVbBase64(): string {
  const buf = new ArrayBuffer(3 * 24);
  const view = new DataView(buf);
  const verts = [
    [0, 0, 0, 0, 0, 1],
    [1, 0, 0, 0, 0, 1],
    [0, 1, 0, 0, 0, 1],
  ];
  verts.forEach((v, idx) => {
    v.forEach((f, c) => view.setFloat32(idx * 24 + c * 4, f, true));
  });
  return encodeBytesBase64(new Uint8Array(buf));
}

function makeSimpleIbBase64(): string {
  return encodeBytesBase64(new Uint8Array(new Uint32Array([0, 1, 2]).buffer));
}

describe('loadMod3dScene', () => {
  beforeEach(() => {
    invalidateMod3dSceneCache();
    mockResolveManifest.mockReset();
    mockReadBuffer.mockReset();
    mockResolveTexture.mockReset();
  });

  it('merges toggle branches into decoded cache, handles default-empty fallback, and respects cache invalidation', async () => {
    const vbB64 = makeSimpleVbBase64();
    const ibB64 = makeSimpleIbBase64();

    const manifest: Mod3dManifest = {
      folder_path: 'Mod/A',
      fingerprint: 'fp-1',
      profile_id: 'gimi_toon',
      up_axis: 'y',
      reconstruct_normal_z: true,
      has_emission_map: false,
      warnings: [],
      textures: [],
      toggles: [
        { var_name: '$swap', label: 'Swap', key: '8', values: [0, 1, 2], default_value: 0 },
      ],
      fallback_face_fbx: null,
      draws: [
        {
          id: 'draw-v1',
          ini_rel_path: 'mod.ini',
          section_name: 'TextureOverrideBodyV1',
          condition: '$swap == 1',
          vertex_buffer: {
            resource_name: 'ResV1Pos',
            rel_path: 'v1.buf',
            size_bytes: 72,
            stride: 24,
            format: null,
          },
          index_buffer: {
            resource_name: 'ResV1Ib',
            rel_path: 'v1.ib',
            size_bytes: 12,
            stride: null,
            format: 'DXGI_FORMAT_R32_UINT',
          },
          texcoord_buffer: null,
          blend_buffer: null,
          start_index: 0,
          index_count: 3,
          base_vertex: 0,
          is_auto_draw: false,
          textures: [],
        },
        {
          id: 'draw-v2',
          ini_rel_path: 'mod.ini',
          section_name: 'TextureOverrideBodyV2',
          condition: '$swap == 2',
          vertex_buffer: {
            resource_name: 'ResV2Pos',
            rel_path: 'v2.buf',
            size_bytes: 72,
            stride: 24,
            format: null,
          },
          index_buffer: {
            resource_name: 'ResV2Ib',
            rel_path: 'v2.ib',
            size_bytes: 12,
            stride: null,
            format: 'DXGI_FORMAT_R32_UINT',
          },
          texcoord_buffer: null,
          blend_buffer: null,
          start_index: 0,
          index_count: 3,
          base_vertex: 0,
          is_auto_draw: false,
          textures: [],
        },
      ],
    };

    mockResolveManifest.mockResolvedValue(manifest);
    mockReadBuffer.mockImplementation(async (_g, _f, rel: string) =>
      rel.endsWith('.ib') ? ibB64 : vbB64,
    );

    // Default $swap == 0 matches 0 draws -> fallback activates $swap == 1 and updates resolved toggle default.
    const first = await loadMod3dScene('gimi', 'Mod/A', 'ModA', null, 'gimi_toon', 1024);
    expect(first.payload.toggles?.[0]?.default_value).toBe(1);
    expect(first.payload.meshes.map((m) => m.id)).toEqual(['draw-v1']);
    expect(mockReadBuffer).toHaveBeenCalledTimes(2);

    // Switching to $swap == 2 decodes draw-v2 and preserves draw-v1 in cached payload meshes.
    const second = await loadMod3dScene('gimi', 'Mod/A', 'ModA', null, 'gimi_toon', 1024, {
      $swap: 2,
    });
    expect(second.payload.meshes.map((m) => m.id)).toEqual(['draw-v1', 'draw-v2']);
    expect(mockReadBuffer).toHaveBeenCalledTimes(4);

    // Invalidating that specific mod forces fresh buffer decoding on next load.
    invalidateMod3dSceneCache('gimi', 'Mod/A');
    const afterInvalidation = await loadMod3dScene(
      'gimi',
      'Mod/A',
      'ModA',
      null,
      'gimi_toon',
      1024,
      {
        $swap: 1,
      },
    );
    expect(afterInvalidation.payload.meshes.map((m) => m.id)).toEqual(['draw-v1']);
    expect(mockReadBuffer).toHaveBeenCalledTimes(6);
  });

  it('detects texture-only override mods and classifies base_asset vs mod faceSource', async () => {
    const textureOnlyManifest: Mod3dManifest = {
      folder_path: 'Mod/TexOnly',
      fingerprint: 'fp-texonly',
      profile_id: 'gimi_toon',
      up_axis: 'y',
      reconstruct_normal_z: true,
      has_emission_map: false,
      warnings: [],
      textures: [{ role: 'diffuse', rel_path: 'Face.png', abs_path: 'C:/Mods/Face.png' }],
      toggles: [],
      fallback_face_fbx: null,
      draws: [],
    };
    mockResolveManifest.mockResolvedValueOnce(textureOnlyManifest);
    mockResolveTexture.mockResolvedValueOnce('C:/Cache/Face.png');

    const texOnly = await loadMod3dScene('gimi', 'Mod/TexOnly', 'TexOnly', null, 'gimi_toon', 512);
    expect(texOnly.payload.hasFaceOrTextureOverrideOnly).toBe(true);
    expect(texOnly.payload.meshes).toHaveLength(0);
    expect(texOnly.payload.faceSource).toBe('none');

    const baseAssetFaceManifest: Mod3dManifest = {
      folder_path: 'Mod/BaseFace',
      fingerprint: 'fp-baseface',
      profile_id: 'zzmi_packed',
      up_axis: 'z',
      reconstruct_normal_z: true,
      has_emission_map: false,
      warnings: [],
      textures: [],
      toggles: [],
      fallback_face_fbx: null,
      draws: [
        {
          id: 'baseasset-face-0',
          ini_rel_path: 'mod.ini',
          section_name: 'TextureOverrideMiyabiFace',
          condition: null,
          vertex_buffer: {
            resource_name: 'ResFacePos',
            rel_path: 'cachedbaseasset::zzmi/Miyabi/Face.buf',
            size_bytes: 72,
            stride: 24,
            format: null,
          },
          index_buffer: {
            resource_name: 'ResFaceIb',
            rel_path: 'cachedbaseasset::zzmi/Miyabi/Face.ib',
            size_bytes: 12,
            stride: null,
            format: 'DXGI_FORMAT_R32_UINT',
          },
          texcoord_buffer: null,
          blend_buffer: null,
          start_index: 0,
          index_count: 3,
          base_vertex: 0,
          is_auto_draw: false,
          textures: [],
        },
      ],
    };
    mockResolveManifest.mockResolvedValueOnce(baseAssetFaceManifest);
    const vbB64 = makeSimpleVbBase64();
    const ibB64 = makeSimpleIbBase64();
    mockReadBuffer.mockImplementation(async (_g, _f, rel: string) =>
      rel.endsWith('.ib') ? ibB64 : vbB64,
    );

    const withBaseFace = await loadMod3dScene(
      'zzmi',
      'Mod/BaseFace',
      'BaseFace',
      null,
      'zzmi_packed',
      512,
    );
    expect(withBaseFace.payload.hasFaceOrTextureOverrideOnly).toBe(false);
    expect(withBaseFace.payload.faceSource).toBe('base_asset');
  });

  it('returns safe fallback payload with warning when manifest resolution fails', async () => {
    const warnSpy = vi.spyOn(console, 'warn').mockImplementation(() => {});
    mockResolveManifest.mockRejectedValueOnce(new Error('disk offline'));

    const res = await loadMod3dScene(
      'gimi',
      'Mod/Missing',
      'Missing',
      'C:/thumb.png',
      'gimi_toon',
      512,
    );
    expect(res.fingerprint).toBeNull();
    expect(res.payload.meshes).toEqual([]);
    expect(res.payload.previewTextureUrl).toBe('asset://local/C:/thumb.png');
    expect(res.warnings.length).toBeGreaterThan(0);
    warnSpy.mockRestore();
  });
});
