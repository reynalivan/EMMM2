export const MAX_THUMBNAIL_IMAGE_BYTES = 10 * 1024 * 1024;

const ALLOWED_RASTER_IMAGE_MIME_TYPES = new Set([
  'image/png',
  'image/jpeg',
  'image/webp',
  'image/gif',
]);

function isSupportedRasterImageType(mimeType: string): boolean {
  return ALLOWED_RASTER_IMAGE_MIME_TYPES.has(mimeType.trim().toLowerCase());
}

export async function readRasterImageBytes(blob: Blob): Promise<number[]> {
  if (blob.type && !isSupportedRasterImageType(blob.type)) {
    throw new Error('Unsupported image format. Use PNG, JPEG, WebP, or GIF.');
  }
  if (typeof blob.size === 'number' && blob.size > MAX_THUMBNAIL_IMAGE_BYTES) {
    throw new Error('Image too large. Max 10MB.');
  }
  const bytes = new Uint8Array(await blob.arrayBuffer());
  if (bytes.byteLength > MAX_THUMBNAIL_IMAGE_BYTES) {
    throw new Error('Image too large. Max 10MB.');
  }
  return Array.from(bytes);
}

export async function readClipboardRasterImage(): Promise<{
  blob: Blob;
  bytes: number[];
} | null> {
  const items = await navigator.clipboard.read();
  for (const item of items) {
    const imageType = item.types.find((type) => isSupportedRasterImageType(type));
    if (!imageType) {
      continue;
    }
    const blob = await item.getType(imageType);
    const bytes = await readRasterImageBytes(blob);
    return { blob, bytes };
  }
  return null;
}
