import { describe, expect, it } from 'vitest';
import { parseConstantBufferPoseMatrices } from './poseBufferParser';

describe('poseBufferParser', () => {
  it('parses 3x4 constant-buffer rows into column-major 4x4 matrices', () => {
    const dump = [
      'cb0[0].x 1.0',
      'cb0[0].y 0.0',
      'cb0[0].z 0.0',
      'cb0[0].w 2.5',
      'cb0[1].x 0.0',
      'cb0[1].y 1.0',
      'cb0[1].z 0.0',
      'cb0[1].w -1.0',
      'cb0[2].x 0.0',
      'cb0[2].y 0.0',
      'cb0[2].z 1.0',
      'cb0[2].w 3.0',
    ].join('\n');

    const mats = parseConstantBufferPoseMatrices(dump);
    expect(mats).toHaveLength(1);
    expect(Array.from(mats[0]!)).toEqual([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 2.5, -1, 3, 1]);
  });

  it('respects startVec4 and endVec4 bounds and ignores trailing incomplete rows', () => {
    const lines: string[] = [];
    for (let v = 0; v < 7; v += 1) {
      for (let c = 0; c < 4; c += 1) {
        lines.push(`buf[${v}].${c} ${v * 10 + c}`);
      }
    }
    lines.push('buf[7].0 999');

    const mats = parseConstantBufferPoseMatrices(lines.join('\n'), {
      startVec4: 3,
      endVec4: 5,
    });
    expect(mats).toHaveLength(1);
    // Row 0 = [30, 31, 32, 33], Row 1 = [40, 41, 42, 43], Row 2 = [50, 51, 52, 53]
    expect(mats[0]![12]).toBe(33);
    expect(mats[0]![13]).toBe(43);
    expect(mats[0]![14]).toBe(53);
  });
});
