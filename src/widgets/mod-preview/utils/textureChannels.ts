export interface ChannelMask {
  r: boolean;
  g: boolean;
  b: boolean;
  a: boolean;
}

export const ALL_CHANNELS_MASK: ChannelMask = {
  r: true,
  g: true,
  b: true,
  a: true,
};

export function countActiveChannels(mask: ChannelMask): number {
  return (mask.r ? 1 : 0) + (mask.g ? 1 : 0) + (mask.b ? 1 : 0) + (mask.a ? 1 : 0);
}

export function isDefaultChannelMask(mask: ChannelMask): boolean {
  return mask.r && mask.g && mask.b && mask.a;
}

/**
 * Applies an RGBA channel mask directly onto an RGBA pixel buffer (in-place).
 * Matches AnimeStudio's texture preview convention: isolating Alpha alone
 * renders the alpha channel as opaque grayscale so masks are readable.
 */
export function applyChannelMaskRgba(pixels: Uint8ClampedArray, mask: ChannelMask): void {
  if (isDefaultChannelMask(mask)) return;

  const activeCount = countActiveChannels(mask);
  const soloAlpha = activeCount === 1 && mask.a;

  for (let i = 0; i + 3 < pixels.length; i += 4) {
    if (soloAlpha) {
      const alpha = pixels[i + 3];
      pixels[i] = alpha;
      pixels[i + 1] = alpha;
      pixels[i + 2] = alpha;
      pixels[i + 3] = 255;
      continue;
    }

    if (!mask.r) pixels[i] = 0;
    if (!mask.g) pixels[i + 1] = 0;
    if (!mask.b) pixels[i + 2] = 0;
    if (!mask.a) pixels[i + 3] = 255;
  }
}
