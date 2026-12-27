import * as THREE from 'three';
import { describe, expect, it } from 'vitest';
import { exportSceneToGlbBytes, validateGlbBuffer } from './glbExporter';

function buildGlbFixture(
  gltfJson: Record<string, unknown>,
  binBytes: Uint8Array,
  overrides?: {
    magic?: number;
    version?: number;
    jsonType?: number;
    binType?: number;
    declaredLengthOffset?: number;
  },
): ArrayBuffer {
  const rawJson = new TextEncoder().encode(JSON.stringify(gltfJson));
  const jsonPad = (4 - (rawJson.byteLength % 4)) % 4;
  const jsonChunkLen = rawJson.byteLength + jsonPad;
  const binPad = (4 - (binBytes.byteLength % 4)) % 4;
  const binChunkLen = binBytes.byteLength + binPad;
  const hasBin = binChunkLen > 0;
  const totalLen = 12 + 8 + jsonChunkLen + (hasBin ? 8 + binChunkLen : 0);

  const buf = new ArrayBuffer(totalLen);
  const view = new DataView(buf);
  const bytes = new Uint8Array(buf);

  view.setUint32(0, overrides?.magic ?? 0x46546c67, true);
  view.setUint32(4, overrides?.version ?? 2, true);
  view.setUint32(8, totalLen + (overrides?.declaredLengthOffset ?? 0), true);

  view.setUint32(12, jsonChunkLen, true);
  view.setUint32(16, overrides?.jsonType ?? 0x4e4f534a, true);
  bytes.set(rawJson, 20);
  for (let i = 0; i < jsonPad; i += 1) bytes[20 + rawJson.byteLength + i] = 0x20;

  if (hasBin) {
    const binOffset = 20 + jsonChunkLen;
    view.setUint32(binOffset, binChunkLen, true);
    view.setUint32(binOffset + 4, overrides?.binType ?? 0x004e4942, true);
    bytes.set(binBytes, binOffset + 8);
  }
  return buf;
}

describe('glbExporter (GLB v2 validation & lazy GLTFExporter)', () => {
  it('accepts a structurally valid GLB v2 buffer', () => {
    const bin = new Uint8Array(36);
    const glb = buildGlbFixture(
      {
        asset: { version: '2.0' },
        buffers: [{ byteLength: 36 }],
        bufferViews: [{ buffer: 0, byteOffset: 0, byteLength: 36 }],
        accessors: [{ bufferView: 0, byteOffset: 0, componentType: 5126, count: 3, type: 'VEC3' }],
        meshes: [{ primitives: [{ attributes: { POSITION: 0 } }] }],
      },
      bin,
    );
    const result = validateGlbBuffer(glb);
    expect(result.ok).toBe(true);
    if (result.ok) {
      expect(result.byteLength).toBe(glb.byteLength);
      expect(result.binLength).toBe(36);
      expect(result.meshCount).toBe(1);
      expect(result.accessorCount).toBe(1);
    }
  });

  it('rejects bad magic, version, length mismatch, chunk order, and buffer bounds', () => {
    const validBin = new Uint8Array(16);
    const validJson = {
      asset: { version: '2.0' },
      buffers: [{ byteLength: 16 }],
      bufferViews: [{ buffer: 0, byteOffset: 0, byteLength: 16 }],
      accessors: [{ bufferView: 0, count: 1 }],
      meshes: [],
    };

    expect(validateGlbBuffer(buildGlbFixture(validJson, validBin, { magic: 0x12345678 })).ok).toBe(
      false,
    );
    expect(validateGlbBuffer(buildGlbFixture(validJson, validBin, { version: 1 })).ok).toBe(false);
    expect(
      validateGlbBuffer(buildGlbFixture(validJson, validBin, { declaredLengthOffset: 4 })).ok,
    ).toBe(false);
    expect(
      validateGlbBuffer(buildGlbFixture(validJson, validBin, { jsonType: 0x004e4942 })).ok,
    ).toBe(false);
    expect(
      validateGlbBuffer(buildGlbFixture(validJson, validBin, { binType: 0x4e4f534a })).ok,
    ).toBe(false);

    const overflowBuf = buildGlbFixture(
      {
        asset: { version: '2.0' },
        buffers: [{ byteLength: 64 }],
        bufferViews: [{ buffer: 0, byteOffset: 0, byteLength: 64 }],
        accessors: [{ bufferView: 0, count: 4 }],
      },
      new Uint8Array(16),
    );
    const overflowRes = validateGlbBuffer(overflowBuf);
    expect(overflowRes.ok).toBe(false);
    if (!overflowRes.ok) {
      expect(overflowRes.problems.some((p) => p.includes('exceeds BIN chunk'))).toBe(true);
    }
  });

  it('lazily exports a Three.js scene to valid GLB bytes while hiding and restoring excluded nodes', async () => {
    const root = new THREE.Group();
    const bodyMesh = new THREE.Mesh(
      new THREE.BoxGeometry(0.2, 0.4, 0.2),
      new THREE.MeshBasicMaterial({ color: 0xffffff }),
    );
    bodyMesh.name = 'CharacterBody';
    const skullProxy = new THREE.Mesh(
      new THREE.SphereGeometry(0.08, 8, 8),
      new THREE.MeshBasicMaterial({ color: 0xcccccc }),
    );
    skullProxy.name = '__emmm_skull_proxy__';
    root.add(bodyMesh, skullProxy);

    const bytes = await exportSceneToGlbBytes(root, {
      excludeNames: new Set(['__emmm_skull_proxy__']),
    });
    expect(bytes.byteLength).toBeGreaterThan(20);
    // Visibility of excluded node is always restored after export.
    expect(skullProxy.visible).toBe(true);

    const copyBuf = new Uint8Array(bytes).buffer;
    const check = validateGlbBuffer(copyBuf);
    expect(check.ok).toBe(true);
    if (check.ok) {
      expect(check.meshCount).toBe(1);
    }

    bodyMesh.geometry.dispose();
    bodyMesh.material.dispose();
    skullProxy.geometry.dispose();
    skullProxy.material.dispose();
  });
});
