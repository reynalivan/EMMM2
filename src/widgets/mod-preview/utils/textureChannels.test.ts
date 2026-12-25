import { describe, expect, it } from 'vitest';
import {
  ALL_CHANNELS_MASK,
  applyChannelMaskRgba,
  countActiveChannels,
  isDefaultChannelMask,
} from './textureChannels';

describe('textureChannels', () => {
  it('leaves pixels untouched when all channels are enabled', () => {
    const pixels = new Uint8ClampedArray([10, 20, 30, 40]);
    applyChannelMaskRgba(pixels, ALL_CHANNELS_MASK);
    expect(Array.from(pixels)).toEqual([10, 20, 30, 40]);
    expect(isDefaultChannelMask(ALL_CHANNELS_MASK)).toBe(true);
    expect(countActiveChannels(ALL_CHANNELS_MASK)).toBe(4);
  });

  it('isolates single RGB channel with opaque alpha', () => {
    const pixels = new Uint8ClampedArray([200, 120, 60, 80]);
    applyChannelMaskRgba(pixels, { r: true, g: false, b: false, a: false });
    expect(Array.from(pixels)).toEqual([200, 0, 0, 255]);
  });

  it('renders solo alpha channel as opaque grayscale', () => {
    const pixels = new Uint8ClampedArray([200, 120, 60, 128]);
    applyChannelMaskRgba(pixels, { r: false, g: false, b: false, a: true });
    expect(Array.from(pixels)).toEqual([128, 128, 128, 255]);
  });

  it('keeps alpha transparency when combined with at least one color channel', () => {
    const pixels = new Uint8ClampedArray([200, 120, 60, 90]);
    applyChannelMaskRgba(pixels, { r: false, g: true, b: false, a: true });
    expect(Array.from(pixels)).toEqual([0, 120, 0, 90]);
  });
});
