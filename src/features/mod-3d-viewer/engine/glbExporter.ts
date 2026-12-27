import type * as ThreeTypes from 'three';

const GLB_MAGIC = 0x46546c67; // 'glTF'
const GLB_VERSION = 2;
const GLB_CHUNK_JSON = 0x4e4f534a; // 'JSON'
const GLB_CHUNK_BIN = 0x004e4942; // 'BIN\0'

export type GlbValidationResult =
  | {
      ok: true;
      byteLength: number;
      jsonLength: number;
      binLength: number;
      meshCount: number;
      accessorCount: number;
    }
  | {
      ok: false;
      problems: string[];
    };

export interface ExportGlbOptions {
  excludeNames?: ReadonlySet<string>;
}

interface GltfBuffer {
  byteLength?: unknown;
}

interface GltfBufferView {
  buffer?: unknown;
  byteOffset?: unknown;
  byteLength?: unknown;
}

interface GltfAccessor {
  bufferView?: unknown;
  byteOffset?: unknown;
  count?: unknown;
}

interface GltfRoot {
  buffers?: unknown;
  bufferViews?: unknown;
  accessors?: unknown;
  meshes?: unknown;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function validateJsonTables(
  parsed: GltfRoot,
  binLength: number,
  problems: string[],
): { meshCount: number; accessorCount: number } {
  const buffers = Array.isArray(parsed.buffers) ? (parsed.buffers as GltfBuffer[]) : [];
  const bufferViews = Array.isArray(parsed.bufferViews)
    ? (parsed.bufferViews as GltfBufferView[])
    : [];
  const accessors = Array.isArray(parsed.accessors) ? (parsed.accessors as GltfAccessor[]) : [];
  const meshes = Array.isArray(parsed.meshes) ? parsed.meshes : [];

  const bufferLengths: number[] = [];
  for (let i = 0; i < buffers.length; i += 1) {
    const b = buffers[i];
    const byteLen = isRecord(b) && typeof b.byteLength === 'number' ? b.byteLength : -1;
    if (!Number.isInteger(byteLen) || byteLen < 0) {
      problems.push(`Invalid buffers[${i}].byteLength.`);
      bufferLengths.push(0);
      continue;
    }
    if (i === 0 && byteLen > binLength) {
      problems.push(`buffers[0].byteLength (${byteLen}) exceeds BIN chunk length (${binLength}).`);
    }
    bufferLengths.push(byteLen);
  }

  for (let i = 0; i < bufferViews.length; i += 1) {
    const bv = bufferViews[i];
    if (!isRecord(bv)) {
      problems.push(`bufferViews[${i}] is not an object.`);
      continue;
    }
    const bufferIdx = typeof bv.buffer === 'number' ? bv.buffer : -1;
    const byteOffset = typeof bv.byteOffset === 'number' ? bv.byteOffset : 0;
    const byteLength = typeof bv.byteLength === 'number' ? bv.byteLength : -1;
    if (!Number.isInteger(bufferIdx) || bufferIdx < 0 || bufferIdx >= bufferLengths.length) {
      problems.push(`bufferViews[${i}].buffer index (${String(bv.buffer)}) is out of range.`);
      continue;
    }
    if (byteOffset < 0 || byteLength < 0 || byteOffset + byteLength > bufferLengths[bufferIdx]!) {
      problems.push(`bufferViews[${i}] exceeds buffers[${bufferIdx}] bounds.`);
    }
  }

  for (let i = 0; i < accessors.length; i += 1) {
    const acc = accessors[i];
    if (!isRecord(acc)) {
      problems.push(`accessors[${i}] is not an object.`);
      continue;
    }
    const count = typeof acc.count === 'number' ? acc.count : -1;
    if (!Number.isInteger(count) || count < 0) {
      problems.push(`accessors[${i}].count is invalid.`);
    }
    if (acc.bufferView === undefined) continue;
    const bvIdx = typeof acc.bufferView === 'number' ? acc.bufferView : -1;
    if (!Number.isInteger(bvIdx) || bvIdx < 0 || bvIdx >= bufferViews.length) {
      problems.push(
        `accessors[${i}].bufferView index (${String(acc.bufferView)}) is out of range.`,
      );
      continue;
    }
    const bv = bufferViews[bvIdx];
    const bvLen = isRecord(bv) && typeof bv.byteLength === 'number' ? bv.byteLength : 0;
    const accOffset = typeof acc.byteOffset === 'number' ? acc.byteOffset : 0;
    if (accOffset < 0 || accOffset > bvLen) {
      problems.push(`accessors[${i}].byteOffset (${accOffset}) exceeds bufferView[${bvIdx}].`);
    }
  }

  return { meshCount: meshes.length, accessorCount: accessors.length };
}

/**
 * Validates binary GLB v2 layout inspired by HairDeck `vrm/check.py`:
 * header magic/version/length, 4-byte chunk alignment, JSON-first + BIN-second chunk order,
 * JSON syntax, `buffers[0].byteLength <= binLength`, and bufferView/accessor bounds.
 */
export function validateGlbBuffer(buffer: ArrayBuffer): GlbValidationResult {
  const problems: string[] = [];
  const totalBytes = buffer.byteLength;
  if (totalBytes < 20) {
    return {
      ok: false,
      problems: [`GLB buffer too short (${totalBytes} bytes; minimum 20 bytes).`],
    };
  }

  const view = new DataView(buffer);
  const magic = view.getUint32(0, true);
  if (magic !== GLB_MAGIC) {
    problems.push(
      `Invalid GLB magic 0x${magic.toString(16)} (expected 0x${GLB_MAGIC.toString(16)}).`,
    );
  }
  const version = view.getUint32(4, true);
  if (version !== GLB_VERSION) {
    problems.push(`Unsupported GLB version ${version} (expected ${GLB_VERSION}).`);
  }
  const declaredLength = view.getUint32(8, true);
  if (declaredLength !== totalBytes) {
    problems.push(
      `Header byteLength (${declaredLength}) does not match buffer length (${totalBytes}).`,
    );
  }

  let offset = 12;
  const jsonLen = view.getUint32(offset, true);
  const jsonType = view.getUint32(offset + 4, true);
  offset += 8;
  if (jsonType !== GLB_CHUNK_JSON) {
    problems.push(
      `First chunk type 0x${jsonType.toString(16)} is not JSON (0x${GLB_CHUNK_JSON.toString(16)}).`,
    );
  }
  if (jsonLen % 4 !== 0) {
    problems.push(`JSON chunk length (${jsonLen}) is not 4-byte aligned.`);
  }
  if (offset + jsonLen > totalBytes) {
    problems.push(`JSON chunk overflows buffer (${offset + jsonLen} > ${totalBytes}).`);
    return { ok: false, problems };
  }

  let parsed: GltfRoot | null = null;
  try {
    const jsonBytes = new Uint8Array(buffer, offset, jsonLen);
    const jsonText = new TextDecoder('utf-8').decode(jsonBytes);
    const raw: unknown = JSON.parse(jsonText);
    if (!isRecord(raw)) {
      problems.push('GLB JSON root is not an object.');
    } else {
      parsed = raw;
    }
  } catch (err) {
    problems.push(`Invalid GLB JSON chunk: ${err instanceof Error ? err.message : String(err)}`);
  }
  offset += jsonLen;

  let binLen = 0;
  if (offset < totalBytes) {
    if (offset + 8 > totalBytes) {
      problems.push('Truncated BIN chunk header.');
      return { ok: false, problems };
    }
    binLen = view.getUint32(offset, true);
    const binType = view.getUint32(offset + 4, true);
    offset += 8;
    if (binType !== GLB_CHUNK_BIN) {
      problems.push(
        `Second chunk type 0x${binType.toString(16)} is not BIN (0x${GLB_CHUNK_BIN.toString(16)}).`,
      );
    }
    if (binLen % 4 !== 0) {
      problems.push(`BIN chunk length (${binLen}) is not 4-byte aligned.`);
    }
    if (offset + binLen > totalBytes) {
      problems.push(`BIN chunk overflows buffer (${offset + binLen} > ${totalBytes}).`);
      return { ok: false, problems };
    }
    offset += binLen;
  }

  if (offset !== totalBytes) {
    problems.push(`Trailing unparsed bytes after BIN chunk (${totalBytes - offset} bytes).`);
  }

  const counts = parsed
    ? validateJsonTables(parsed, binLen, problems)
    : { meshCount: 0, accessorCount: 0 };

  if (problems.length > 0) {
    return { ok: false, problems };
  }

  return {
    ok: true,
    byteLength: totalBytes,
    jsonLength: jsonLen,
    binLength: binLen,
    meshCount: counts.meshCount,
    accessorCount: counts.accessorCount,
  };
}

/**
 * Lazily imports Three.js `GLTFExporter`, temporarily hides excluded helper nodes,
 * exports a binary `.glb`, validates chunk integrity with `validateGlbBuffer`,
 * and always restores visibility in `finally`.
 */
export async function exportSceneToGlbBytes(
  rootObject: ThreeTypes.Object3D,
  options?: ExportGlbOptions,
): Promise<Uint8Array> {
  const excludeNames = options?.excludeNames;
  const hiddenRestore: Array<{ node: ThreeTypes.Object3D; visible: boolean }> = [];

  if (excludeNames && excludeNames.size > 0) {
    rootObject.traverse((node) => {
      if (excludeNames.has(node.name)) {
        hiddenRestore.push({ node, visible: node.visible });
        node.visible = false;
      }
    });
  }

  try {
    const { GLTFExporter } = await import('three/examples/jsm/exporters/GLTFExporter.js');
    const exporter = new GLTFExporter();
    const result = await exporter.parseAsync(rootObject, { binary: true });
    if (!(result instanceof ArrayBuffer)) {
      throw new Error('GLTFExporter did not return binary ArrayBuffer output.');
    }
    const validation = validateGlbBuffer(result);
    if (!validation.ok) {
      throw new Error(`Exported GLB failed validation: ${validation.problems.join('; ')}`);
    }
    return new Uint8Array(result);
  } finally {
    for (const entry of hiddenRestore) {
      entry.node.visible = entry.visible;
    }
  }
}
