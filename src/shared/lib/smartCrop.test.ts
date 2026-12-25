import { describe, expect, it } from 'vitest';
import { computeSmartCropFromPixels } from './smartCrop';

function createBuffer(width: number, height: number): Uint8ClampedArray {
  return new Uint8ClampedArray(width * height * 4);
}

function paintChecker(
  buf: Uint8ClampedArray,
  width: number,
  x0: number,
  y0: number,
  x1: number,
  y1: number,
) {
  for (let y = y0; y < y1; y++) {
    for (let x = x0; x < x1; x++) {
      const idx = (y * width + x) * 4;
      const v = (x + y) % 2 === 0 ? 255 : 0;
      buf[idx] = v;
      buf[idx + 1] = v;
      buf[idx + 2] = v;
      buf[idx + 3] = 255;
    }
  }
}

describe('smartCrop', () => {
  it('focuses on high-edge region and ignores transparent background', () => {
    const width = 40;
    const height = 20;
    const buf = createBuffer(width, height); // all transparent (alpha 0)
    // Paint dense detail on the right side
    paintChecker(buf, width, 28, 2, 38, 18);

    const edgeCrop = computeSmartCropFromPixels(buf, width, height, 0.75, 'edge');
    expect(edgeCrop.x).toBeGreaterThan(0.65);

    const entropyCrop = computeSmartCropFromPixels(buf, width, height, 0.75, 'entropy');
    expect(entropyCrop.x).toBeGreaterThan(0.65);
  });

  it('returns exact center for center mode', () => {
    const buf = createBuffer(20, 20);
    expect(computeSmartCropFromPixels(buf, 20, 20, 0.75, 'center')).toEqual({
      x: 0.5,
      y: 0.5,
      scale: 1,
    });
  });
});
