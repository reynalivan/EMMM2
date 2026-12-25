import { describe, expect, it, vi } from 'vitest';
import {
  MAX_THUMBNAIL_IMAGE_BYTES,
  readClipboardRasterImage,
  readRasterImageBytes,
} from './imageClipboard';

describe('imageClipboard', () => {
  it('rejects non-raster MIME types and oversized blobs before reading bytes', async () => {
    const svgBlob = new Blob(['<svg/>'], { type: 'image/svg+xml' });
    await expect(readRasterImageBytes(svgBlob)).rejects.toThrow('Unsupported image format');

    const arrayBuffer = vi.fn();
    const hugeBlob = {
      type: 'image/png',
      size: MAX_THUMBNAIL_IMAGE_BYTES + 1,
      arrayBuffer,
    } as unknown as Blob;
    await expect(readRasterImageBytes(hugeBlob)).rejects.toThrow('Image too large');
    expect(arrayBuffer).not.toHaveBeenCalled();
  });

  it('skips SVG clipboard items and reads supported raster images', async () => {
    const pngBytes = Uint8Array.from([137, 80, 78, 71]);
    const svgItem = {
      types: ['image/svg+xml'],
      getType: vi.fn(),
    };
    const pngItem = {
      types: ['image/png'],
      getType: vi.fn().mockResolvedValue(new Blob([pngBytes], { type: 'image/png' })),
    };
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { read: vi.fn().mockResolvedValue([svgItem, pngItem]) },
    });

    const result = await readClipboardRasterImage();

    expect(svgItem.getType).not.toHaveBeenCalled();
    expect(result?.bytes).toEqual([137, 80, 78, 71]);
  });
});
