import { describe, expect, it } from 'vitest';
import {
  decodeDrawSlice,
  decodeIndexBuffer,
  decodeUint16SplitUvs,
  decodeUint16UnormUvs,
  decodeVertexBuffer,
  detectAllZeroAlpha,
  reconstructNormalZ,
  selectBestTexcoordUvs,
} from './bufferDecoder';

function buildTriangleBuffers() {
  const vb = new ArrayBuffer(3 * 32);
  const vbView = new DataView(vb);
  const verts = [
    [0, 0, 0, 0, 0, 1, 0, 0],
    [1, 0, 0, 0, 0, 1, 1, 0],
    [0, 1, 0, 0, 0, 1, 0, 1],
  ];
  verts.forEach((v, idx) => {
    v.forEach((f, c) => vbView.setFloat32(idx * 32 + c * 4, f, true));
  });

  const ib = new Uint32Array([0, 1, 2]);
  return {
    vbBytes: new Uint8Array(vb),
    ibBytes: new Uint8Array(ib.buffer),
  };
}

describe('bufferDecoder', () => {
  it('decodes a valid float32 position+normal+uv triangle draw', () => {
    const { vbBytes, ibBytes } = buildTriangleBuffers();
    const slice = decodeDrawSlice({
      vbBytes,
      vbStride: 32,
      ibBytes,
      ibFormat: 'DXGI_FORMAT_R32_UINT',
      startIndex: 0,
      indexCount: 3,
      baseVertex: 0,
    });
    expect(slice).not.toBeNull();
    expect(slice!.positions.length).toBe(9);
    expect(slice!.normals).not.toBeNull();
    expect(slice!.uvs).not.toBeNull();
    expect(Array.from(slice!.indices)).toEqual([0, 1, 2]);
  });

  it('rejects out-of-range index references and tiny buffers', () => {
    const { vbBytes } = buildTriangleBuffers();
    const badIb = new Uint8Array(new Uint32Array([0, 1, 99]).buffer);
    expect(decodeIndexBuffer(badIb, 'DXGI_FORMAT_R32_UINT', 0, 3, 0, 3)).toBeNull();
    expect(decodeVertexBuffer(vbBytes.slice(0, 8), 32)).toBeNull();
  });

  it('reconstructs normal Z, detects all-zero alpha, and decodes uint16 UNORM UVs', () => {
    expect(reconstructNormalZ(0, 0)).toBeCloseTo(1, 5);
    expect(reconstructNormalZ(0.6, 0.8)).toBeCloseTo(0, 5);
    expect(detectAllZeroAlpha(new Uint8Array([10, 20, 30, 0, 40, 50, 60, 0]))).toBe(true);
    expect(detectAllZeroAlpha(new Uint8Array([10, 20, 30, 0, 40, 50, 60, 255]))).toBe(false);

    const tc = new Uint8Array(8);
    const view = new DataView(tc.buffer);
    view.setUint16(0, 32768, true);
    view.setUint16(2, 65535, true);
    const uvs = decodeUint16UnormUvs(tc, 4, 0, 2);
    expect(uvs).not.toBeNull();
    expect(uvs![0]).toBeCloseTo(0.5, 2);
    expect(uvs![1]).toBeCloseTo(0, 2);
  });

  it('decodes GIMI separated vb0 Position (stride 40) + vb1 Texcoord (stride 12/20) UVs at offset 4 instead of COLOR bytes', () => {
    const vbBytes = new Uint8Array(3 * 40);
    const vbView = new DataView(vbBytes.buffer);
    const verts = [
      [0, 0, 0, 0, 0, 1],
      [1, 0, 0, 0, 0, 1],
      [0, 1, 0, 0, 0, 1],
    ];
    verts.forEach((v, idx) => {
      v.forEach((f, c) => vbView.setFloat32(idx * 40 + c * 4, f, true));
    });

    // Mimic real GIMI Texcoord.buf (stride 20): [R,G,B,A] = [255, 128, 128, 50] at offset 0, UV0 at offset 4.
    const tcBytes = new Uint8Array(3 * 20);
    const tcView = new DataView(tcBytes.buffer);
    const uvsInput = [
      [0.8746, 0.0751],
      [0.8745, 0.0791],
      [0.8821, 0.077],
    ];
    uvsInput.forEach(([u, v], idx) => {
      const base = idx * 20;
      tcBytes[base] = 255;
      tcBytes[base + 1] = 128;
      tcBytes[base + 2] = 128;
      tcBytes[base + 3] = 50;
      tcView.setFloat32(base + 4, u, true);
      tcView.setFloat32(base + 8, v, true);
      tcView.setFloat32(base + 12, 0.5, true);
      tcView.setFloat32(base + 16, 0.5, true);
    });

    const ibBytes = new Uint8Array(new Uint32Array([0, 1, 2]).buffer);
    const slice = decodeDrawSlice({
      vbBytes,
      vbStride: 40,
      ibBytes,
      ibFormat: 'DXGI_FORMAT_R32_UINT',
      tcBytes,
      tcStride: 20,
      startIndex: 0,
      indexCount: 3,
      baseVertex: 0,
    });
    expect(slice).not.toBeNull();
    expect(slice!.uvs![0]).toBeCloseTo(0.8746, 3);
    expect(slice!.uvs![1]).toBeCloseTo(1 - 0.0751, 3);
    expect(slice!.colors).not.toBeNull();
    expect(slice!.colors![0]).toBeCloseTo(1, 3);
  });

  it('samples UVs across the whole vertex buffer even when initial vertices sit at origin', () => {
    const vertCount = 32;
    const vbBytes = new Uint8Array(vertCount * 40);
    const tcBytes = new Uint8Array(vertCount * 12);
    const tcView = new DataView(tcBytes.buffer);
    for (let i = 16; i < vertCount; i += 1) {
      const base = i * 12;
      tcBytes[base] = 255;
      tcView.setFloat32(base + 4, 0.25 + (i - 16) * 0.02, true);
      tcView.setFloat32(base + 8, 0.65, true);
    }
    const ibBytes = new Uint8Array(new Uint32Array([0, 16, 17]).buffer);
    const slice = decodeDrawSlice({
      vbBytes,
      vbStride: 40,
      ibBytes,
      ibFormat: 'DXGI_FORMAT_R32_UINT',
      tcBytes,
      tcStride: 12,
      startIndex: 0,
      indexCount: 3,
      baseVertex: 0,
    });
    expect(slice).not.toBeNull();
    expect(slice!.uvs![16 * 2]).toBeCloseTo(0.25, 3);
    expect(slice!.uvs![16 * 2 + 1]).toBeCloseTo(0.35, 3);
  });

  it('expands trianglestrip index buffers with alternating winding order', () => {
    const stripIb = new Uint8Array(new Uint16Array([0, 1, 2, 3]).buffer);
    const expanded = decodeIndexBuffer(
      stripIb,
      'DXGI_FORMAT_R16_UINT',
      0,
      4,
      0,
      4,
      'trianglestrip',
    );
    expect(expanded).not.toBeNull();
    expect(Array.from(expanded!)).toEqual([0, 1, 2, 1, 3, 2]);
  });

  it('decodes non-contiguous uint16 split UVs (U@0, V@4) and allows tiled UV range', () => {
    const tc = new Uint8Array(2 * 8);
    const view = new DataView(tc.buffer);
    view.setUint16(0, 32768, true);
    view.setUint16(4, 16384, true);
    const split = decodeUint16SplitUvs(tc, 8, 0, 1);
    expect(split).not.toBeNull();
    expect(split![0]).toBeCloseTo(0.5, 2);
    expect(split![1]).toBeCloseTo(0.75, 2);

    // Build 60 non-degenerate triangles where float32 UV correlates with 3D area and U tiles > 1.0.
    const vertCount = 180;
    const positions = new Float32Array(vertCount * 3);
    const indices = new Uint16Array(vertCount);
    const tcTiled = new Uint8Array(vertCount * 8);
    const tcView = new DataView(tcTiled.buffer);
    for (let t = 0; t < 60; t += 1) {
      const s = 0.2 + t * 0.05;
      const baseV = t * 3;
      const pts: Array<[number, number]> = [
        [0, 0],
        [s, 0],
        [0, s],
      ];
      pts.forEach(([x, y], k) => {
        const v = baseV + k;
        positions[v * 3] = x;
        positions[v * 3 + 1] = y;
        indices[v] = v;
        tcView.setFloat32(v * 8, 0.5 + x * 0.4, true);
        tcView.setFloat32(v * 8 + 4, y * 0.3, true);
      });
    }
    const chosen = selectBestTexcoordUvs(tcTiled, 8, vertCount, positions, indices, true);
    expect(chosen).not.toBeNull();
  });
});
