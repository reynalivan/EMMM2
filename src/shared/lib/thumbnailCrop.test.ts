import { describe, expect, it } from 'vitest';
import { buildThumbnailCropStyle, clampThumbnailCrop } from './thumbnailCrop';

describe('thumbnailCrop helpers', () => {
  it('clamps focus coordinates and zoom factor safely', () => {
    expect(clampThumbnailCrop({ x: -0.4, y: 1.8, scale: 8 })).toEqual({
      x: 0,
      y: 1,
      scale: 4,
    });
    expect(clampThumbnailCrop({ x: Number.NaN, y: 0.25, scale: 0.2 })).toEqual({
      x: 0.5,
      y: 0.25,
      scale: 1,
    });
  });

  it('builds CSS positioning styles with optional zoom transform', () => {
    expect(buildThumbnailCropStyle(null)).toBeUndefined();
    expect(buildThumbnailCropStyle({ x: 0.25, y: 0.75, scale: 1 })).toEqual({
      objectPosition: '25.0% 75.0%',
      transformOrigin: '25.0% 75.0%',
      transform: undefined,
    });
    expect(buildThumbnailCropStyle({ x: 0.5, y: 0.5, scale: 1.5 })).toEqual({
      objectPosition: '50.0% 50.0%',
      transformOrigin: '50.0% 50.0%',
      transform: 'scale(1.50)',
    });
  });
});
