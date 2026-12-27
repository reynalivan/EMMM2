import { describe, expect, it } from 'vitest';
import {
  CANONICAL_FACE_WIDTH_W,
  computePortraitCropBounds,
  estimateFaceWidthW,
  estimateHeadFrame,
  isInsideSkullEllipsoid,
} from './headFrame';
import type { Bounds3 } from './meshMath';

describe('headFrame (canonical face-width W & calibrated skull ellipsoid)', () => {
  it('prioritizes cavityWidthX > neckRingRadius * 3.1 > 0.132 * anatHeight and clamps to [0.095, 0.21]', () => {
    expect(
      estimateFaceWidthW({
        cavityWidthX: 0.152,
        neckRingRadius: 0.04,
        anatHeight: 1.05,
      }),
    ).toBeCloseTo(0.152, 5);

    expect(
      estimateFaceWidthW({
        cavityWidthX: null,
        neckRingRadius: 0.045,
        anatHeight: 1.05,
      }),
    ).toBeCloseTo(0.045 * 3.1, 5);

    // Chibi (~1.05m)
    expect(estimateFaceWidthW({ anatHeight: 1.05 })).toBeCloseTo(0.132 * 1.05, 5);
    // Tall (~1.95m) clamps to 0.21
    expect(estimateFaceWidthW({ anatHeight: 1.95 })).toBe(0.21);
    // Tiny clamps to 0.095
    expect(estimateFaceWidthW({ cavityWidthX: 0.06 })).toBe(0.095);
    // Missing falls back to canonical 0.145
    expect(estimateFaceWidthW({})).toBe(CANONICAL_FACE_WIDTH_W);
  });

  it('matches HairDeck calibrated skull ellipsoid constants relative to faceTopO', () => {
    const W = 0.15;
    const frame = estimateHeadFrame({
      neckY: 1.25,
      centerX: 0.01,
      centerZ: -0.02,
      cavityWidthX: W,
      faceTopO: [0.01, 1.48, 0.05],
    });

    expect(frame.faceWidthW).toBeCloseTo(W, 6);
    expect(frame.faceCenter[0]).toBeCloseTo(0.01, 6);
    expect(frame.faceCenter[1]).toBeCloseTo(1.48 - 0.547 * W, 6);
    expect(frame.faceCenter[2]).toBeCloseTo(0.05, 6);

    expect(frame.skullRadii[0]).toBeCloseTo(0.405 * W, 6);
    expect(frame.skullRadii[1]).toBeCloseTo(0.5 * W, 6);
    expect(frame.skullRadii[2]).toBeCloseTo(0.5 * W, 6);

    expect(frame.skullCenter[0]).toBeCloseTo(frame.faceCenter[0], 6);
    expect(frame.skullCenter[1]).toBeCloseTo(frame.faceCenter[1] + 0.1 * W, 6);
    expect(frame.skullCenter[2]).toBeCloseTo(frame.faceCenter[2] - 0.2 * W, 6);
  });

  it('aligns skull top flush with crownY when explicit faceTopO is omitted', () => {
    const frame = estimateHeadFrame({
      neckY: 1.25,
      centerX: 0,
      centerZ: 0,
      cavityWidthX: 0.144,
      crownY: 1.47,
    });
    expect(frame.skullCenter[1] + frame.skullRadii[1]).toBeCloseTo(1.47, 4);
    expect(frame.skullCenter[2]).toBeCloseTo(0, 5);
  });

  it('classifies points inside/outside the skull ellipsoid including marginW', () => {
    const frame = estimateHeadFrame({
      neckY: 1.25,
      centerX: 0,
      centerZ: 0,
      cavityWidthX: 0.145,
    });
    const [sx, sy, sz] = frame.skullCenter;
    const [rx] = frame.skullRadii;

    expect(isInsideSkullEllipsoid(sx, sy, sz, frame)).toBe(true);
    expect(isInsideSkullEllipsoid(sx + rx * 0.99, sy, sz, frame)).toBe(true);
    expect(isInsideSkullEllipsoid(sx + rx * 1.02, sy, sz, frame)).toBe(false);
    expect(isInsideSkullEllipsoid(sx + rx * 1.02, sy, sz, frame, 0.05)).toBe(true);
  });

  it('computes square-padded portrait crop bounds covering head and upper hair with 8% margin', () => {
    const bodyBounds: Bounds3 = {
      minX: -0.35,
      maxX: 0.35,
      minY: 0,
      maxY: 1.62,
      minZ: -0.25,
      maxZ: 0.25,
      height: 1.62,
    };
    const frame = estimateHeadFrame({
      neckY: 1.25,
      centerX: 0,
      centerZ: 0,
      cavityWidthX: 0.15,
      crownY: 1.48,
    });
    const crop = computePortraitCropBounds(bodyBounds, frame, 0.08);
    const width = crop.maxX - crop.minX;
    const height = crop.maxY - crop.minY;

    expect(width).toBeCloseTo(height, 5);
    expect(crop.height).toBeCloseTo(height, 5);
    expect(crop.minY).toBeGreaterThan(0.9);
    expect(crop.maxY).toBeGreaterThanOrEqual(frame.skullCenter[1] + frame.skullRadii[1]);
    expect(crop.minX).toBeLessThan(frame.skullCenter[0] - frame.skullRadii[0]);
    expect(crop.maxX).toBeGreaterThan(frame.skullCenter[0] + frame.skullRadii[0]);
  });

  it('handles narrow/degenerate bounds gracefully without NaN', () => {
    const tinyBounds: Bounds3 = {
      minX: -0.02,
      maxX: 0.02,
      minY: 1.35,
      maxY: 1.42,
      minZ: -0.02,
      maxZ: 0.02,
      height: 0.07,
    };
    const frame = estimateHeadFrame({
      neckY: 1.25,
      centerX: 0,
      centerZ: 0,
      cavityWidthX: 0.145,
    });
    const crop = computePortraitCropBounds(tinyBounds, frame, 0.08);
    expect(Number.isFinite(crop.minX)).toBe(true);
    expect(Number.isFinite(crop.maxY)).toBe(true);
    expect(crop.maxX - crop.minX).toBeGreaterThan(frame.faceWidthW);
  });
});
