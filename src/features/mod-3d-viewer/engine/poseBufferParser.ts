export interface PoseMatrixOptions {
  /** Start vec4 index (inclusive), in multiples of 4 floats. */
  startVec4?: number;
  /** End vec4 index (inclusive). `0` or omitted reads to the end. */
  endVec4?: number;
}

/**
 * Parses a 3DMigoto constant-buffer text dump (`buf*` / `cb*` lines containing
 * scalar floats) into column-major 4x4 affine bone matrices compatible with
 * `THREE.Matrix4.fromArray`. Every 3 consecutive vec4 rows define one 3x4 matrix.
 */
export function parseConstantBufferPoseMatrices(
  text: string,
  options: PoseMatrixOptions = {},
): Float32Array[] {
  const startVec4 = Math.max(0, options.startVec4 ?? 0);
  const endVec4 = options.endVec4 ?? 0;
  const rows: Array<[number, number, number, number]> = [];
  let current: number[] = [];
  let vec4Index = 0;

  for (const rawLine of text.split(/\r?\n/)) {
    const line = rawLine.trim();
    if (!line.startsWith('buf') && !line.startsWith('cb')) continue;
    const parts = line.split(/\s+/);
    if (parts.length < 2) continue;
    const value = Number.parseFloat(parts[1] ?? '');
    if (!Number.isFinite(value)) continue;
    current.push(value);
    if (current.length === 4) {
      if (vec4Index >= startVec4) {
        rows.push([current[0]!, current[1]!, current[2]!, current[3]!]);
      }
      current = [];
      vec4Index += 1;
      if (endVec4 > 0 && vec4Index > endVec4) break;
    }
  }

  const matrices: Float32Array[] = [];
  for (let i = 0; i + 2 < rows.length; i += 3) {
    const r0 = rows[i]!;
    const r1 = rows[i + 1]!;
    const r2 = rows[i + 2]!;
    // Store in Three.js column-major order: col0, col1, col2, col3.
    matrices.push(
      new Float32Array([
        r0[0],
        r1[0],
        r2[0],
        0,
        r0[1],
        r1[1],
        r2[1],
        0,
        r0[2],
        r1[2],
        r2[2],
        0,
        r0[3],
        r1[3],
        r2[3],
        1,
      ]),
    );
  }
  return matrices;
}
