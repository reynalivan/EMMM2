import type { CSSProperties } from 'react';
import type { ThumbnailCrop } from '@/shared/api/tauri/bindings';

export function clampThumbnailCrop(crop: ThumbnailCrop): ThumbnailCrop {
  return {
    x: Number.isFinite(crop.x) ? Math.min(1, Math.max(0, crop.x)) : 0.5,
    y: Number.isFinite(crop.y) ? Math.min(1, Math.max(0, crop.y)) : 0.5,
    scale: Number.isFinite(crop.scale) ? Math.min(4, Math.max(1, crop.scale)) : 1,
  };
}

/**
 * Compute CSS object-position and transform origin/scale for a non-destructive
 * user-defined thumbnail crop. Returns `undefined` when no crop is set.
 */
export function buildThumbnailCropStyle(
  crop: ThumbnailCrop | null | undefined,
): Pick<CSSProperties, 'objectPosition' | 'transformOrigin' | 'transform'> | undefined {
  if (!crop) return undefined;
  const safe = clampThumbnailCrop(crop);
  const posX = `${(safe.x * 100).toFixed(1)}%`;
  const posY = `${(safe.y * 100).toFixed(1)}%`;
  return {
    objectPosition: `${posX} ${posY}`,
    transformOrigin: `${posX} ${posY}`,
    transform: safe.scale > 1.001 ? `scale(${safe.scale.toFixed(2)})` : undefined,
  };
}
