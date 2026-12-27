import { describe, expect, it } from 'vitest';
import { shouldFlipFbxFaceUvV } from './fbxFaceExtractor';
import {
  computeCanonicalAabb,
  fromCanonical,
  shouldMirrorX,
  smoothstep,
  toCanonical,
  wendlandC2,
} from './meshMath';

describe('meshMath', () => {
  it('round-trips canonical Y-up and Z-up coordinates cleanly', () => {
    for (const upAxis of ['y', 'z'] as const) {
      const [cx, cy, cz] = toCanonical(0.25, -0.4, 1.35, upAxis);
      const [rx, ry, rz] = fromCanonical(cx, cy, cz, upAxis);
      expect(rx).toBeCloseTo(0.25, 6);
      expect(ry).toBeCloseTo(-0.4, 6);
      expect(rz).toBeCloseTo(1.35, 6);
    }
  });

  it('evaluates smoothstep and wendlandC2 boundary values accurately', () => {
    expect(smoothstep(0.2, 0.8, 0.1)).toBe(0);
    expect(smoothstep(0.2, 0.8, 0.5)).toBeCloseTo(0.5, 6);
    expect(smoothstep(0.2, 0.8, 0.9)).toBe(1);
    expect(wendlandC2(0)).toBe(1);
    expect(wendlandC2(1)).toBe(0);
    expect(wendlandC2(1.5)).toBe(0);
    expect(wendlandC2(0.5)).toBeGreaterThan(0);
  });

  it('auto-detects X-axis mirroring on asymmetric head slices', () => {
    const fbxHead: Array<[number, number, number]> = [];
    const modHeadMirrored: Array<[number, number, number]> = [];
    const modHeadSame: Array<[number, number, number]> = [];
    for (let i = 0; i < 20; i += 1) {
      const x = 0.04 + i * 0.005;
      const y = 1.52 + (i % 5) * 0.03;
      const z = 0.05 + (i % 3) * 0.02;
      fbxHead.push([x, y, z]);
      modHeadMirrored.push([-x, y, z]);
      modHeadSame.push([x, y, z]);
    }
    expect(shouldMirrorX(modHeadMirrored, fbxHead)).toBe(true);
    expect(shouldMirrorX(modHeadSame, fbxHead)).toBe(false);
  });

  it('flips FBX face UV.v only for DirectX/Unity .dds face diffuses', () => {
    expect(shouldFlipFbxFaceUvV('cachedbaseasset::gimi/Aino/AinoFaceADiffuse.dds')).toBe(true);
    expect(shouldFlipFbxFaceUvV('GanyuFaceHeadDiffuse.DDS')).toBe(true);
    expect(
      shouldFlipFbxFaceUvV(
        'cachedbaseasset::gimi/Ganyu/Avatar_Girl_Bow_Ganyu_Tex_Face_Diffuse.png',
      ),
    ).toBe(false);
    expect(shouldFlipFbxFaceUvV(null)).toBe(false);
  });

  it('canonicalizes Z-up vertex positions in computeCanonicalAabb', () => {
    const bounds = computeCanonicalAabb(
      [{ positions: new Float32Array([0.1, 0.2, 0.0, -0.3, 0.4, 1.8]) }],
      'z',
    );
    expect(bounds).not.toBeNull();
    expect(bounds!.minY).toBeCloseTo(0.0, 5);
    expect(bounds!.maxY).toBeCloseTo(1.8, 5);
    expect(bounds!.height).toBeCloseTo(1.8, 5);
    expect(bounds!.minZ).toBeCloseTo(-0.4, 5);
    expect(bounds!.maxZ).toBeCloseTo(-0.2, 5);
  });
});
