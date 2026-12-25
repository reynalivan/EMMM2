import type { ThumbnailCrop } from '@/shared/api/tauri/bindings';
import { clampThumbnailCrop } from './thumbnailCrop';

export type SmartCropMode = 'center' | 'edge' | 'entropy';

const MAX_SAMPLE_DIM = 160;
const ALPHA_THRESHOLD = 16;

function alphaAwareGray(data: Uint8ClampedArray, idx: number): number {
  const alpha = data[idx + 3] ?? 255;
  if (alpha < ALPHA_THRESHOLD) return 0;
  return (data[idx] + data[idx + 1] + data[idx + 2]) / 3;
}

function buildEdgeScoreMap(data: Uint8ClampedArray, width: number, height: number): Float32Array {
  const scores = new Float32Array(width * height);
  for (let y = 1; y < height - 1; y++) {
    for (let x = 1; x < width - 1; x++) {
      const g = (cx: number, cy: number) => alphaAwareGray(data, (cy * width + cx) * 4);
      const gx =
        -g(x - 1, y - 1) +
        g(x + 1, y - 1) -
        2 * g(x - 1, y) +
        2 * g(x + 1, y) -
        g(x - 1, y + 1) +
        g(x + 1, y + 1);
      const gy =
        -g(x - 1, y - 1) -
        2 * g(x, y - 1) -
        g(x + 1, y - 1) +
        g(x - 1, y + 1) +
        2 * g(x, y + 1) +
        g(x + 1, y + 1);
      scores[y * width + x] = Math.hypot(gx, gy);
    }
  }
  return scores;
}

function buildEntropyScoreMap(
  data: Uint8ClampedArray,
  width: number,
  height: number,
): Float32Array {
  const scores = new Float32Array(width * height);
  const radius = 2;
  for (let y = radius; y < height - radius; y++) {
    for (let x = radius; x < width - radius; x++) {
      let sum = 0;
      let sumSq = 0;
      let count = 0;
      for (let dy = -radius; dy <= radius; dy++) {
        for (let dx = -radius; dx <= radius; dx++) {
          const idx = ((y + dy) * width + (x + dx)) * 4;
          if ((data[idx + 3] ?? 255) < ALPHA_THRESHOLD) continue;
          const v = (data[idx] + data[idx + 1] + data[idx + 2]) / 3;
          sum += v;
          sumSq += v * v;
          count++;
        }
      }
      if (count > 1) {
        const mean = sum / count;
        scores[y * width + x] = Math.max(0, sumSq / count - mean * mean);
      }
    }
  }
  return scores;
}

function applyCenterPrior(scores: Float32Array, width: number, height: number, strength: number) {
  const cx = width / 2;
  const cy = height / 2;
  const maxDist = Math.hypot(cx, cy);
  if (maxDist <= 0) return;
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      const dist = Math.hypot(x - cx, y - cy);
      scores[y * width + x] *= 1 - strength * (dist / maxDist);
    }
  }
}

/**
 * Pure RGBA pixel-buffer smart crop focus calculator (normalized 0..1 focal point).
 * Uses alpha-aware grayscale so transparent PNG cutouts do not create artificial edge spikes.
 */
export function computeSmartCropFromPixels(
  data: Uint8ClampedArray,
  width: number,
  height: number,
  targetAspectRatio: number,
  mode: SmartCropMode,
): ThumbnailCrop {
  if (mode === 'center' || width < 4 || height < 4 || !Number.isFinite(targetAspectRatio)) {
    return { x: 0.5, y: 0.5, scale: 1 };
  }

  const scores =
    mode === 'edge'
      ? buildEdgeScoreMap(data, width, height)
      : buildEntropyScoreMap(data, width, height);
  applyCenterPrior(scores, width, height, mode === 'edge' ? 0.22 : 0.15);

  const sourceRatio = width / height;
  let winW = width;
  let winH = height;
  if (sourceRatio > targetAspectRatio) {
    winW = Math.max(1, Math.min(width, Math.round(height * targetAspectRatio)));
  } else {
    winH = Math.max(1, Math.min(height, Math.round(width / targetAspectRatio)));
  }

  // Build 2D prefix sum for O(width * height) sliding window scoring.
  const stride = width + 1;
  const integral = new Float64Array(stride * (height + 1));
  for (let y = 0; y < height; y++) {
    let rowSum = 0;
    for (let x = 0; x < width; x++) {
      rowSum += scores[y * width + x];
      integral[(y + 1) * stride + (x + 1)] = integral[y * stride + (x + 1)] + rowSum;
    }
  }

  let bestScore = -1;
  let bestX = Math.floor((width - winW) / 2);
  let bestY = Math.floor((height - winH) / 2);

  for (let y = 0; y <= height - winH; y++) {
    for (let x = 0; x <= width - winW; x++) {
      const sum =
        integral[(y + winH) * stride + (x + winW)] -
        integral[y * stride + (x + winW)] -
        integral[(y + winH) * stride + x] +
        integral[y * stride + x];
      if (sum > bestScore) {
        bestScore = sum;
        bestX = x;
        bestY = y;
      }
    }
  }

  const centerX = (bestX + winW / 2) / width;
  const centerY = (bestY + winH / 2) / height;
  return clampThumbnailCrop({ x: centerX, y: centerY, scale: 1 });
}

/**
 * Compute a smart crop suggestion from an already-loaded HTMLImageElement via an offscreen canvas.
 * Throws if the canvas context is unavailable or tainted by cross-origin restrictions.
 */
export function suggestSmartCropFromImage(
  image: HTMLImageElement,
  targetAspectRatio: number,
  mode: SmartCropMode,
): ThumbnailCrop {
  if (mode === 'center') {
    return { x: 0.5, y: 0.5, scale: 1 };
  }
  const natW = image.naturalWidth || image.width;
  const natH = image.naturalHeight || image.height;
  if (natW <= 0 || natH <= 0) {
    return { x: 0.5, y: 0.5, scale: 1 };
  }
  const scale = Math.min(1, MAX_SAMPLE_DIM / Math.max(natW, natH));
  const sampleW = Math.max(8, Math.round(natW * scale));
  const sampleH = Math.max(8, Math.round(natH * scale));

  const canvas = document.createElement('canvas');
  canvas.width = sampleW;
  canvas.height = sampleH;
  const ctx = canvas.getContext('2d', { willReadFrequently: true });
  if (!ctx) {
    return { x: 0.5, y: 0.5, scale: 1 };
  }
  ctx.drawImage(image, 0, 0, sampleW, sampleH);
  const { data } = ctx.getImageData(0, 0, sampleW, sampleH);
  return computeSmartCropFromPixels(data, sampleW, sampleH, targetAspectRatio, mode);
}
