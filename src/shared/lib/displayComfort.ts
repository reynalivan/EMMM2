import type { DisplayComfortConfig } from '@/shared/api/tauri/bindings';

export const DEFAULT_DISPLAY_COMFORT: DisplayComfortConfig = {
  ui_scale: 1.0,
  glass_blur_intensity: 1.0,
  reduce_motion_override: false,
};

export function normalizeDisplayComfort(
  raw: Partial<DisplayComfortConfig> | null | undefined,
): DisplayComfortConfig {
  const scale = Number(raw?.ui_scale);
  const blur = Number(raw?.glass_blur_intensity);
  return {
    ui_scale: Number.isFinite(scale) ? Math.min(1.25, Math.max(0.85, scale)) : 1.0,
    glass_blur_intensity: Number.isFinite(blur) ? Math.min(1.5, Math.max(0.0, blur)) : 1.0,
    reduce_motion_override: Boolean(raw?.reduce_motion_override),
  };
}

let cachedReduceMotionOverride = false;
let cachedGlassBlurIntensity = 1.0;
const listeners = new Set<() => void>();

export function getReduceMotionOverride(): boolean {
  return cachedReduceMotionOverride;
}

export function getGlassBlurIntensity(): number {
  return cachedGlassBlurIntensity;
}

export function subscribeDisplayComfort(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

export function subscribeReduceMotionOverride(listener: () => void): () => void {
  return subscribeDisplayComfort(listener);
}

/**
 * Apply live Display Comfort scaling, frosted glass blur intensity multiplier, and
 * reduced-motion override CSS attributes directly on the root element.
 */
export function applyDisplayComfortToRoot(comfort: DisplayComfortConfig | null | undefined): void {
  const safe = normalizeDisplayComfort(comfort);
  if (typeof document !== 'undefined') {
    const root = document.documentElement;
    root.style.setProperty('--emmm-ui-scale', safe.ui_scale.toFixed(2));
    root.style.setProperty('--emmm-glass-blur-scale', safe.glass_blur_intensity.toFixed(2));
    root.style.fontSize = `${(safe.ui_scale * 100).toFixed(1)}%`;
    if (safe.reduce_motion_override) {
      root.setAttribute('data-reduce-motion', 'true');
    } else {
      root.removeAttribute('data-reduce-motion');
    }
  }
  if (
    cachedReduceMotionOverride !== safe.reduce_motion_override ||
    cachedGlassBlurIntensity !== safe.glass_blur_intensity
  ) {
    cachedReduceMotionOverride = safe.reduce_motion_override;
    cachedGlassBlurIntensity = safe.glass_blur_intensity;
    listeners.forEach((fn) => fn());
  }
}
