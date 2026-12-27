export interface DecodedMeshSlice {
  positions: Float32Array;
  normals: Float32Array | null;
  uvs: Float32Array | null;
  colors: Float32Array | null;
  outlineWeights?: Float32Array | null;
  indices: Uint16Array | Uint32Array;
}

const MAX_VERTICES = 600_000;
const MAX_INDICES = 4_000_000;

export function decodeBase64ToBytes(base64: string): Uint8Array {
  const clean = base64.trim();
  const typedUint8 = Uint8Array as typeof Uint8Array & {
    fromBase64?: (input: string) => Uint8Array;
  };
  if (typeof typedUint8.fromBase64 === 'function') {
    return typedUint8.fromBase64(clean);
  }
  const binary = window.atob(clean);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i += 1) {
    bytes[i] = binary.charCodeAt(i);
  }
  return bytes;
}

function isFiniteTriplet(x: number, y: number, z: number): boolean {
  return (
    Number.isFinite(x) &&
    Number.isFinite(y) &&
    Number.isFinite(z) &&
    Math.abs(x) < 1e4 &&
    Math.abs(y) < 1e4 &&
    Math.abs(z) < 1e4
  );
}

/**
 * Decodes IEEE-754 float16 (half) stored as uint16 LE.
 */
function readFloat16LE(view: DataView, byteOffset: number): number {
  const h = view.getUint16(byteOffset, true);
  const s = (h & 0x8000) >> 15;
  const e = (h & 0x7c00) >> 10;
  const f = h & 0x03ff;
  if (e === 0) {
    return (s ? -1 : 1) * Math.pow(2, -14) * (f / 1024);
  }
  if (e === 0x1f) {
    return f ? Number.NaN : (s ? -1 : 1) * Number.POSITIVE_INFINITY;
  }
  return (s ? -1 : 1) * Math.pow(2, e - 15) * (1 + f / 1024);
}

/**
 * Parses a 3DMigoto index buffer using `DXGI_FORMAT_R16_UINT` or `DXGI_FORMAT_R32_UINT`.
 * Returns null if the buffer is empty, misaligned, or exceeds safety limits.
 */
export function decodeIndexBuffer(
  ibBytes: Uint8Array,
  format: string | null | undefined,
  startIndex: number,
  indexCount: number | null,
  baseVertex: number,
  vertexCount: number,
  topology: 'trianglelist' | 'trianglestrip' = 'trianglelist',
): Uint16Array | Uint32Array | null {
  if (vertexCount <= 0 || ibBytes.byteLength === 0) return null;
  const fmt = (format ?? '').toUpperCase();
  const isR16 = fmt.includes('R16_UINT');
  const elemSize = isR16 ? 2 : 4;
  const availableTotal = Math.floor(ibBytes.byteLength / elemSize);
  if (startIndex >= availableTotal) return null;

  const count =
    indexCount === null
      ? availableTotal - startIndex
      : Math.min(indexCount, availableTotal - startIndex);
  if (count < 3 || count > MAX_INDICES) return null;

  const view = new DataView(ibBytes.buffer, ibBytes.byteOffset, ibBytes.byteLength);
  if (topology === 'trianglestrip') {
    const triCount = count - 2;
    const outCount = triCount * 3;
    if (outCount > MAX_INDICES) return null;
    const out = vertexCount > 65535 ? new Uint32Array(outCount) : new Uint16Array(outCount);
    const readIdx = (offsetIdx: number): number | null => {
      const byteOffset = (startIndex + offsetIdx) * elemSize;
      const rawIndex = isR16 ? view.getUint16(byteOffset, true) : view.getUint32(byteOffset, true);
      const shifted = rawIndex + baseVertex;
      return shifted < 0 || shifted >= vertexCount ? null : shifted;
    };
    for (let i = 0; i < triCount; i += 1) {
      const a = readIdx(i);
      const b = readIdx(i + 1);
      const c = readIdx(i + 2);
      if (a === null || b === null || c === null) return null;
      const dst = i * 3;
      if (i % 2 === 1) {
        out[dst] = a;
        out[dst + 1] = c;
        out[dst + 2] = b;
      } else {
        out[dst] = a;
        out[dst + 1] = b;
        out[dst + 2] = c;
      }
    }
    return out;
  }

  const usableCount = count - (count % 3);
  const out = vertexCount > 65535 ? new Uint32Array(usableCount) : new Uint16Array(usableCount);

  for (let i = 0; i < usableCount; i += 1) {
    const byteOffset = (startIndex + i) * elemSize;
    const rawIndex = isR16 ? view.getUint16(byteOffset, true) : view.getUint32(byteOffset, true);
    const shifted = rawIndex + baseVertex;
    if (shifted < 0 || shifted >= vertexCount) {
      return null;
    }
    out[i] = shifted;
  }

  return out;
}

/**
 * Decodes position (float32x3 at offset 0), optional normal (float32x3 at offset 12),
 * and optional UV (from dedicated texcoord buffer or trailing pair inside vb0).
 */
export function decodeVertexBuffer(
  vbBytes: Uint8Array,
  stride: number | null | undefined,
  tcBytes?: Uint8Array | null,
  tcStride?: number | null,
  options?: { skipUvBuffer?: boolean },
): {
  positions: Float32Array;
  normals: Float32Array | null;
  uvs: Float32Array | null;
  colors: Float32Array | null;
  outlineWeights: Float32Array | null;
  vertexCount: number;
} | null {
  if (!stride || stride < 12 || vbBytes.byteLength < stride) return null;
  const vertexCount = Math.floor(vbBytes.byteLength / stride);
  if (vertexCount <= 0 || vertexCount > MAX_VERTICES) return null;

  const view = new DataView(vbBytes.buffer, vbBytes.byteOffset, vbBytes.byteLength);
  const positions = new Float32Array(vertexCount * 3);
  const hasNormals = stride >= 24;
  const normals = hasNormals ? new Float32Array(vertexCount * 3) : null;

  const sampleCount = Math.min(vertexCount, 16);
  let validNormals = 0;
  for (let i = 0; i < vertexCount; i += 1) {
    const base = i * stride;
    const px = view.getFloat32(base, true);
    const py = view.getFloat32(base + 4, true);
    const pz = view.getFloat32(base + 8, true);
    if (!isFiniteTriplet(px, py, pz)) return null;
    positions[i * 3] = px;
    positions[i * 3 + 1] = py;
    positions[i * 3 + 2] = pz;

    if (normals) {
      const nx = view.getFloat32(base + 12, true);
      const ny = view.getFloat32(base + 16, true);
      const nz = view.getFloat32(base + 20, true);
      if (Number.isFinite(nx) && Number.isFinite(ny) && Number.isFinite(nz)) {
        normals[i * 3] = nx;
        normals[i * 3 + 1] = ny;
        normals[i * 3 + 2] = nz;
        if (i < sampleCount) {
          const len = Math.hypot(nx, ny, nz);
          if (len > 0.25 && len < 2.0) validNormals += 1;
        }
      }
    }
  }

  const finalNormals = normals && validNormals >= Math.ceil(sampleCount / 2) ? normals : null;
  const uvDecoded = decodeUvsWithOffset(
    vbBytes,
    stride,
    vertexCount,
    tcBytes,
    tcStride,
    !options?.skipUvBuffer,
  );
  const { colors, outlineWeights } = decodeVertexColorsAndOutlineWeights(
    tcBytes,
    tcStride,
    vertexCount,
    uvDecoded.tcUvOffset,
  );

  return {
    positions,
    normals: finalNormals,
    uvs: uvDecoded.uvs,
    colors,
    outlineWeights,
    vertexCount,
  };
}

/**
 * Decodes packed RGBA8 `COLOR0` from a dedicated Texcoord buffer (common GI/HSR/ZZZ
 * 3DMigoto convention: 4 bytes R8G8B8A8_UNORM at offset 0 when UV0 starts at offset >= 4).
 * Also extracts `COLOR0.a` (HoYo outline thickness taper) into `outlineWeights`.
 */
function decodeVertexColorsAndOutlineWeights(
  tcBytes: Uint8Array | null | undefined,
  tcStride: number | null | undefined,
  vertexCount: number,
  tcUvOffset: number | null,
): { colors: Float32Array | null; outlineWeights: Float32Array | null } {
  if (
    !tcBytes ||
    !tcStride ||
    tcStride < 12 ||
    Math.floor(tcBytes.byteLength / tcStride) < vertexCount
  ) {
    return { colors: null, outlineWeights: null };
  }
  // If UV0 starts at offset 0 (e.g. EFMI stride-12: float32x2 UV@0 + 4B extra@8),
  // bytes 0..4 are float32 U, NOT RGBA8 COLOR0.
  if (tcUvOffset === 0) {
    return { colors: null, outlineWeights: null };
  }
  const sample = Math.min(vertexCount, 32);
  let nonZero = 0;
  let varies = false;
  let alphaVaries = false;
  let alphaNonZero = 0;
  const firstR = tcBytes[0];
  const firstG = tcBytes[1];
  const firstB = tcBytes[2];
  const firstA = tcBytes[3];
  for (let i = 0; i < sample; i += 1) {
    const base = i * tcStride;
    const r = tcBytes[base]!;
    const g = tcBytes[base + 1]!;
    const b = tcBytes[base + 2]!;
    const a = tcBytes[base + 3]!;
    if (r !== 0 || g !== 0 || b !== 0) nonZero += 1;
    if (r !== firstR || g !== firstG || b !== firstB) varies = true;
    if (a !== 0) alphaNonZero += 1;
    if (a !== firstA) alphaVaries = true;
  }
  if (nonZero === 0 && !varies) {
    return { colors: null, outlineWeights: null };
  }

  const colors = new Float32Array(vertexCount * 3);
  const keepOutlineAlpha = alphaVaries || (alphaNonZero > 0 && firstA !== 255);
  const outlineWeights = keepOutlineAlpha ? new Float32Array(vertexCount) : null;
  for (let i = 0; i < vertexCount; i += 1) {
    const base = i * tcStride;
    colors[i * 3] = tcBytes[base]! / 255;
    colors[i * 3 + 1] = tcBytes[base + 1]! / 255;
    colors[i * 3 + 2] = tcBytes[base + 2]! / 255;
    if (outlineWeights) {
      outlineWeights[i] = tcBytes[base + 3]! / 255;
    }
  }
  return { colors, outlineWeights };
}

/**
 * Reconstructs Z component of a tangent-space normal map stored as XY-only (e.g. WWMI/ZZMI).
 */
export function reconstructNormalZ(nx: number, ny: number): number {
  const sq = Math.max(0, 1 - (nx * nx + ny * ny));
  return Math.sqrt(sq);
}

/**
 * Detects diffuse textures whose alpha channel is uniformly 0 (common in DDS dumps),
 * signaling the renderer to treat the texture as opaque instead of invisible.
 */
export function detectAllZeroAlpha(rgbaBytes: Uint8Array): boolean {
  if (rgbaBytes.byteLength < 4) return false;
  for (let i = 3; i < rgbaBytes.byteLength; i += 4) {
    if (rgbaBytes[i] !== 0) return false;
  }
  return true;
}

function isCredibleUvComponent(val: number): boolean {
  return Number.isFinite(val) && (val === 0 || Math.abs(val) >= 1e-7) && Math.abs(val) <= 16;
}

function isCredibleUvPair(u: number, v: number): boolean {
  return isCredibleUvComponent(u) && isCredibleUvComponent(v);
}

function buildUvCandidates(tcStride: number): Array<{ offset: number; half: boolean }> {
  if (tcStride === 48) {
    return [
      { offset: 16, half: false },
      { offset: 0, half: false },
      { offset: 4, half: false },
    ];
  }
  // Standard GI/HSR/ZZZ separated Texcoord strides pack RGBA8 COLOR at offset 0 and Float32x2 UV0 at offset 4.
  if (tcStride === 12 || tcStride === 20 || tcStride === 28 || tcStride === 36) {
    return [
      { offset: 4, half: false },
      { offset: 0, half: false },
      { offset: 4, half: true },
      { offset: 0, half: true },
    ];
  }
  return [
    { offset: 0, half: false },
    { offset: 4, half: false },
    { offset: 0, half: true },
    { offset: 4, half: true },
  ];
}

function decodeUvsWithOffset(
  vbBytes: Uint8Array,
  vbStride: number,
  vertexCount: number,
  tcBytes?: Uint8Array | null,
  tcStride?: number | null,
  materializeUvs = true,
): { uvs: Float32Array | null; tcUvOffset: number | null } {
  // Prefer dedicated texcoord buffer (vb1/vb2) when aligned with vb0 vertex count.
  if (
    tcBytes &&
    tcStride &&
    tcStride >= 4 &&
    Math.floor(tcBytes.byteLength / tcStride) >= vertexCount
  ) {
    const view = new DataView(tcBytes.buffer, tcBytes.byteOffset, tcBytes.byteLength);
    const candidates = buildUvCandidates(tcStride);
    let chosen: { offset: number; half: boolean } | null = null;
    let fallback1d: { offset: number; half: boolean } | null = null;
    for (const candidate of candidates) {
      const size = candidate.half ? 4 : 8;
      if (candidate.offset + size > tcStride) continue;
      const step = Math.max(1, Math.floor(vertexCount / 512));
      let sampled = 0;
      let ok = 0;
      let minU = Number.POSITIVE_INFINITY;
      let maxU = Number.NEGATIVE_INFINITY;
      let minV = Number.POSITIVE_INFINITY;
      let maxV = Number.NEGATIVE_INFINITY;
      for (let i = 0; i < vertexCount; i += step) {
        const base = i * tcStride + candidate.offset;
        const u = candidate.half ? readFloat16LE(view, base) : view.getFloat32(base, true);
        const v = candidate.half ? readFloat16LE(view, base + 2) : view.getFloat32(base + 4, true);
        sampled += 1;
        if (isCredibleUvPair(u, v)) {
          ok += 1;
          if (u < minU) minU = u;
          if (u > maxU) maxU = u;
          if (v < minV) minV = v;
          if (v > maxV) maxV = v;
        }
      }
      const dU = maxU - minU;
      const dV = maxV - minV;
      const spread = Math.max(dU, dV);
      if (ok < sampled || (sampled > 2 && spread < 1e-4 && minU === 0 && minV === 0)) continue;

      // Require true 2D UV spread (`dU > 0.01 && dV > 0.01`) so EFMI stride=12 buffers
      // (`(u: f32, v: f32, 0.0078125)`) never falsely match offset 4 `(v, const)` with 1D spread!
      const is2dSpread = sampled <= 2 || (dU > 0.01 && dV > 0.01);
      if (is2dSpread) {
        chosen = candidate;
        break;
      }
      if (!fallback1d) {
        fallback1d = candidate;
      }
    }
    const picked = chosen ?? fallback1d;
    if (picked) {
      if (!materializeUvs) {
        return { uvs: null, tcUvOffset: picked.offset };
      }
      const uvs = new Float32Array(vertexCount * 2);
      for (let i = 0; i < vertexCount; i += 1) {
        const base = i * tcStride + picked.offset;
        const u = picked.half ? readFloat16LE(view, base) : view.getFloat32(base, true);
        const v = picked.half ? readFloat16LE(view, base + 2) : view.getFloat32(base + 4, true);
        uvs[i * 2] = u;
        uvs[i * 2 + 1] = 1 - v;
      }
      return { uvs, tcUvOffset: picked.offset };
    }
    // Fallback to uint16 UNORM UV pairs for packed formats (e.g. ZZMI/WWMI/EFMI).
    for (const offset of [0, 4]) {
      if (tcStride < offset + 4) continue;
      let nonZero = 0;
      const sample = Math.min(vertexCount, 12);
      for (let i = 0; i < sample; i += 1) {
        const base = i * tcStride + offset;
        if (view.getUint16(base, true) > 0 || view.getUint16(base + 2, true) > 0) nonZero += 1;
      }
      if (nonZero >= Math.ceil(sample / 2)) {
        if (!materializeUvs) {
          return { uvs: null, tcUvOffset: offset };
        }
        const unormUvs = decodeUint16UnormUvs(tcBytes, tcStride, offset, vertexCount);
        if (unormUvs) return { uvs: unormUvs, tcUvOffset: offset };
      }
    }
  }

  if (!materializeUvs) {
    return { uvs: null, tcUvOffset: null };
  }

  // Fallback for interleaved single-buffer layouts (e.g. stride >= 32: pos + normal + uv).
  if (vbStride >= 32) {
    const view = new DataView(vbBytes.buffer, vbBytes.byteOffset, vbBytes.byteLength);
    const uvOffset = vbStride - 8;
    const sample = Math.min(vertexCount, 12);
    let ok = 0;
    for (let i = 0; i < sample; i += 1) {
      const u = view.getFloat32(i * vbStride + uvOffset, true);
      const v = view.getFloat32(i * vbStride + uvOffset + 4, true);
      if (isCredibleUvPair(u, v)) ok += 1;
    }
    if (ok === sample) {
      const uvs = new Float32Array(vertexCount * 2);
      for (let i = 0; i < vertexCount; i += 1) {
        uvs[i * 2] = view.getFloat32(i * vbStride + uvOffset, true);
        uvs[i * 2 + 1] = 1 - view.getFloat32(i * vbStride + uvOffset + 4, true);
      }
      return { uvs, tcUvOffset: null };
    }
  }

  return { uvs: null, tcUvOffset: null };
}

export function decodeUint16UnormUvs(
  buffer: Uint8Array,
  stride: number,
  offset: number,
  vertexCount: number,
): Float32Array | null {
  if (stride < offset + 4 || Math.floor(buffer.byteLength / stride) < vertexCount) {
    return null;
  }
  const view = new DataView(buffer.buffer, buffer.byteOffset, buffer.byteLength);
  const uvs = new Float32Array(vertexCount * 2);
  for (let i = 0; i < vertexCount; i += 1) {
    const base = i * stride + offset;
    uvs[i * 2] = view.getUint16(base, true) / 65535;
    uvs[i * 2 + 1] = 1 - view.getUint16(base + 2, true) / 65535;
  }
  return uvs;
}

export function decodeUint16SplitUvs(
  buffer: Uint8Array,
  stride: number,
  offset: number,
  vertexCount: number,
): Float32Array | null {
  if (stride < offset + 6 || Math.floor(buffer.byteLength / stride) < vertexCount) {
    return null;
  }
  const view = new DataView(buffer.buffer, buffer.byteOffset, buffer.byteLength);
  const uvs = new Float32Array(vertexCount * 2);
  for (let i = 0; i < vertexCount; i += 1) {
    const base = i * stride + offset;
    uvs[i * 2] = view.getUint16(base, true) / 65535;
    uvs[i * 2 + 1] = 1 - view.getUint16(base + 4, true) / 65535;
  }
  return uvs;
}

type UvReader = (vertexIndex: number, out: [number, number]) => void;

function computeUvAreaCorrelationWithReader(
  positions: Float32Array,
  vertexCount: number,
  readUv: UvReader,
  indices?: Uint16Array | Uint32Array | null,
  maxTriangles = 1500,
): number | null {
  if (vertexCount < 3) return null;

  const xs: number[] = [];
  const ys: number[] = [];
  const triLimit = indices
    ? Math.min(Math.floor(indices.length / 3), maxTriangles)
    : Math.min(Math.floor(vertexCount / 3), maxTriangles);
  const uvA: [number, number] = [0, 0];
  const uvB: [number, number] = [0, 0];
  const uvC: [number, number] = [0, 0];

  for (let t = 0; t < triLimit; t += 1) {
    const a = indices ? indices[t * 3]! : t * 3;
    const b = indices ? indices[t * 3 + 1]! : t * 3 + 1;
    const c = indices ? indices[t * 3 + 2]! : t * 3 + 2;
    if (a >= vertexCount || b >= vertexCount || c >= vertexCount) continue;

    const ax = positions[a * 3]!;
    const ay = positions[a * 3 + 1]!;
    const az = positions[a * 3 + 2]!;
    const ux = positions[b * 3]! - ax;
    const uy = positions[b * 3 + 1]! - ay;
    const uz = positions[b * 3 + 2]! - az;
    const vx = positions[c * 3]! - ax;
    const vy = positions[c * 3 + 1]! - ay;
    const vz = positions[c * 3 + 2]! - az;
    const area3 = 0.5 * Math.hypot(uy * vz - uz * vy, uz * vx - ux * vz, ux * vy - uy * vx);

    readUv(a, uvA);
    readUv(b, uvB);
    readUv(c, uvC);
    const u1 = uvA[0];
    const v1 = uvA[1];
    const area2 = 0.5 * Math.abs((uvB[0] - u1) * (uvC[1] - v1) - (uvC[0] - u1) * (uvB[1] - v1));

    if (area3 > 1e-12 && area2 > 1e-12 && Number.isFinite(area2) && Number.isFinite(area3)) {
      xs.push(Math.log(area3));
      ys.push(Math.log(area2));
    }
  }

  const m = xs.length;
  if (m < 50) return null;
  let mx = 0;
  let my = 0;
  for (let i = 0; i < m; i += 1) {
    mx += xs[i]!;
    my += ys[i]!;
  }
  mx /= m;
  my /= m;
  let sxx = 0;
  let syy = 0;
  let sxy = 0;
  for (let i = 0; i < m; i += 1) {
    const dx = xs[i]! - mx;
    const dy = ys[i]! - my;
    sxx += dx * dx;
    syy += dy * dy;
    sxy += dx * dy;
  }
  if (sxx <= 0 || syy <= 0) return null;
  const corr = sxy / Math.sqrt(sxx * syy);
  const slope = sxy / sxx;
  if (slope <= 0) return 0;
  // Multi-density character atlases (e.g. SRMI Bronya stride-12 f32@4) naturally have
  // log-area slope 1.2..2.0; only penalize extreme slope spikes (> 2.2) so valid float32
  // UVs never lose to accidental uint16 mantissa splits.
  return corr * Math.min(1, 2.2 / slope);
}

/**
 * Scores how well a decoded UV layout preserves 3D triangle area proportions
 * using Pearson correlation of log(area3D) vs log(areaUV), damped by slope.
 */
export function computeUvAreaCorrelation(
  positions: Float32Array,
  uvs: Float32Array,
  indices?: Uint16Array | Uint32Array | null,
  maxTriangles = 1500,
): number | null {
  const vertexCount = Math.min(Math.floor(positions.length / 3), Math.floor(uvs.length / 2));
  return computeUvAreaCorrelationWithReader(
    positions,
    vertexCount,
    (i, out) => {
      out[0] = uvs[i * 2]!;
      out[1] = uvs[i * 2 + 1]!;
    },
    indices,
    maxTriangles,
  );
}

/**
 * Re-evaluates dedicated texcoord UV candidates against decoded 3D positions & indices,
 * supporting float32, float16, uint16 UNORM, and non-contiguous uint16 split (U@0, V@4).
 * Reads directly from DataView during sampling/correlation and allocates only once for the winner.
 */
export function selectBestTexcoordUvs(
  tcBytes: Uint8Array,
  tcStride: number,
  vertexCount: number,
  positions: Float32Array,
  indices?: Uint16Array | Uint32Array | null,
  allowTiled = false,
): Float32Array | null {
  if (tcStride < 4 || Math.floor(tcBytes.byteLength / tcStride) < vertexCount) return null;
  const view = new DataView(tcBytes.buffer, tcBytes.byteOffset, tcBytes.byteLength);
  const posVerts = Math.min(Math.floor(positions.length / 3), vertexCount);
  const minBound = allowTiled ? -4 : 0;
  const maxBound = allowTiled ? 4 : 1;

  interface CandidateResult {
    readUv: UvReader;
    offset: number;
    isFloat: boolean;
    score: number;
  }

  const scored: CandidateResult[] = [];
  const samplePair: [number, number] = [0, 0];

  const tryCandidate = (offset: number, isFloat: boolean, readUv: UvReader) => {
    const step = Math.max(1, Math.floor(vertexCount / 512));
    let sampled = 0;
    let valid = 0;
    let sumU = 0;
    let sumV = 0;
    let sumU2 = 0;
    let sumV2 = 0;
    for (let i = 0; i < vertexCount; i += step) {
      readUv(i, samplePair);
      const u = samplePair[0];
      const v = samplePair[1];
      sampled += 1;
      if (
        Number.isFinite(u) &&
        Number.isFinite(v) &&
        u >= minBound &&
        u <= maxBound &&
        v >= minBound &&
        v <= maxBound
      ) {
        valid += 1;
        sumU += u;
        sumV += v;
        sumU2 += u * u;
        sumV2 += v * v;
      }
    }
    if (valid < sampled * 0.8 || valid === 0) return;
    const stdU = Math.sqrt(Math.max(sumU2 / valid - (sumU / valid) ** 2, 0));
    const stdV = Math.sqrt(Math.max(sumV2 / valid - (sumV / valid) ** 2, 0));
    if (stdU < 0.02 || stdV < 0.02) return;

    const ibCorr = computeUvAreaCorrelationWithReader(positions, posVerts, readUv, indices);
    const seqCorr = computeUvAreaCorrelationWithReader(positions, posVerts, readUv, null);
    const score = Math.max(ibCorr ?? -1, seqCorr ?? -1);
    if (score >= 0.25) {
      scored.push({ readUv, offset, isFloat, score });
    }
  };

  for (const cand of buildUvCandidates(tcStride)) {
    const size = cand.half ? 4 : 8;
    if (cand.offset + size > tcStride) continue;
    const off = cand.offset;
    const readUv: UvReader = cand.half
      ? (i, out) => {
          const base = i * tcStride + off;
          out[0] = readFloat16LE(view, base);
          out[1] = readFloat16LE(view, base + 2);
        }
      : (i, out) => {
          const base = i * tcStride + off;
          out[0] = view.getFloat32(base, true);
          out[1] = view.getFloat32(base + 4, true);
        };
    tryCandidate(off, true, readUv);
  }
  for (const offset of [0, 4]) {
    if (offset + 4 <= tcStride) {
      tryCandidate(offset, false, (i, out) => {
        const base = i * tcStride + offset;
        out[0] = view.getUint16(base, true) / 65535;
        out[1] = view.getUint16(base + 2, true) / 65535;
      });
    }
    if (offset + 6 <= tcStride) {
      tryCandidate(offset, false, (i, out) => {
        const base = i * tcStride + offset;
        out[0] = view.getUint16(base, true) / 65535;
        out[1] = view.getUint16(base + 4, true) / 65535;
      });
    }
  }

  if (scored.length === 0) return null;
  // Prefer valid float32/float16 UV candidates over uint16/split integer interpretations
  // whenever a float candidate achieves strong geometric UV-area correlation.
  const strongFloats = scored.filter((c) => c.isFloat && c.score >= 0.48);
  const pool = strongFloats.length > 0 ? strongFloats : scored;
  const bestScore = Math.max(...pool.map((c) => c.score));
  const close = pool.filter((c) => c.score >= bestScore - 0.06);
  close.sort((a, b) => a.offset - b.offset || Number(b.isFloat) - Number(a.isFloat));

  const winner = close[0]!;
  const out = new Float32Array(vertexCount * 2);
  for (let i = 0; i < vertexCount; i += 1) {
    winner.readUv(i, samplePair);
    out[i * 2] = samplePair[0];
    out[i * 2 + 1] = 1 - samplePair[1];
  }
  return out;
}

export function decodeDrawSliceDetailed(input: {
  vbBytes: Uint8Array;
  vbStride: number | null | undefined;
  ibBytes: Uint8Array;
  ibFormat: string | null | undefined;
  tcBytes?: Uint8Array | null;
  tcStride?: number | null;
  startIndex: number;
  indexCount: number | null;
  baseVertex: number;
  topology?: 'trianglelist' | 'trianglestrip';
  allowTiledUvs?: boolean;
}): { slice: DecodedMeshSlice | null; reason: string | null } {
  if (!input.vbStride || input.vbStride < 12) {
    return { slice: null, reason: `invalid vb0 stride (${input.vbStride ?? 'missing'})` };
  }
  if (input.vbBytes.byteLength < input.vbStride) {
    return {
      slice: null,
      reason: `vb0 too small (${input.vbBytes.byteLength}B < stride ${input.vbStride})`,
    };
  }
  const deferUvAllocation = Boolean(input.tcBytes && input.tcStride);
  const vb = decodeVertexBuffer(input.vbBytes, input.vbStride, input.tcBytes, input.tcStride, {
    skipUvBuffer: deferUvAllocation,
  });
  if (!vb) {
    return {
      slice: null,
      reason: `non-float32 position layout or overflow (stride ${input.vbStride}, ${input.vbBytes.byteLength}B)`,
    };
  }
  const indices =
    decodeIndexBuffer(
      input.ibBytes,
      input.ibFormat,
      input.startIndex,
      input.indexCount,
      input.baseVertex,
      vb.vertexCount,
      input.topology ?? 'trianglelist',
    ) ??
    // Auto-recover misdeclared R32_UINT / R16_UINT index buffers (e.g. Miyabi LegsA, Skirk Head, Bronya C).
    decodeIndexBuffer(
      input.ibBytes,
      (input.ibFormat ?? '').toUpperCase().includes('R16_UINT')
        ? 'DXGI_FORMAT_R32_UINT'
        : 'DXGI_FORMAT_R16_UINT',
      input.startIndex,
      input.indexCount,
      input.baseVertex,
      vb.vertexCount,
      input.topology ?? 'trianglelist',
    );
  if (!indices) {
    return {
      slice: null,
      reason: `index buffer mismatch (format ${input.ibFormat ?? 'R32_UINT'}, start ${input.startIndex}, count ${input.indexCount ?? 'auto'}, verts ${vb.vertexCount})`,
    };
  }
  let finalUvs = vb.uvs;
  if (input.tcBytes && input.tcStride && indices.length >= 150) {
    const refined =
      selectBestTexcoordUvs(
        input.tcBytes,
        input.tcStride,
        vb.vertexCount,
        vb.positions,
        indices,
        input.allowTiledUvs ?? false,
      ) ??
      (input.allowTiledUvs === undefined
        ? selectBestTexcoordUvs(
            input.tcBytes,
            input.tcStride,
            vb.vertexCount,
            vb.positions,
            indices,
            true,
          )
        : null);
    if (refined) finalUvs = refined;
  }
  if (!finalUvs && deferUvAllocation) {
    finalUvs = decodeUvsWithOffset(
      input.vbBytes,
      input.vbStride,
      vb.vertexCount,
      input.tcBytes,
      input.tcStride,
      true,
    ).uvs;
  }
  return {
    slice: {
      positions: vb.positions,
      normals: vb.normals,
      uvs: finalUvs,
      colors: vb.colors,
      outlineWeights: vb.outlineWeights,
      indices,
    },
    reason: null,
  };
}

export function decodeDrawSlice(input: {
  vbBytes: Uint8Array;
  vbStride: number | null | undefined;
  ibBytes: Uint8Array;
  ibFormat: string | null | undefined;
  tcBytes?: Uint8Array | null;
  tcStride?: number | null;
  startIndex: number;
  indexCount: number | null;
  baseVertex: number;
  topology?: 'trianglelist' | 'trianglestrip';
  allowTiledUvs?: boolean;
}): DecodedMeshSlice | null {
  return decodeDrawSliceDetailed(input).slice;
}
