import { beforeEach, describe, expect, it, vi } from 'vitest';
import {
  applyDisplayComfortToRoot,
  DEFAULT_DISPLAY_COMFORT,
  getGlassBlurIntensity,
  getReduceMotionOverride,
  normalizeDisplayComfort,
  subscribeDisplayComfort,
} from './displayComfort';

describe('displayComfort helpers', () => {
  beforeEach(() => {
    applyDisplayComfortToRoot(DEFAULT_DISPLAY_COMFORT);
  });

  it('clamps scale and blur bounds safely', () => {
    expect(
      normalizeDisplayComfort({
        ui_scale: 3.0,
        glass_blur_intensity: -1,
        reduce_motion_override: true,
      }),
    ).toEqual({
      ui_scale: 1.25,
      glass_blur_intensity: 0,
      reduce_motion_override: true,
    });
    expect(
      normalizeDisplayComfort({
        ui_scale: Number.NaN,
        glass_blur_intensity: 99,
        reduce_motion_override: false,
      }),
    ).toEqual({
      ui_scale: 1.0,
      glass_blur_intensity: 1.5,
      reduce_motion_override: false,
    });
  });

  it('updates root attributes, CSS vars, and external-store subscribers', () => {
    const listener = vi.fn();
    const unsub = subscribeDisplayComfort(listener);

    applyDisplayComfortToRoot({
      ui_scale: 1.15,
      glass_blur_intensity: 0.4,
      reduce_motion_override: true,
    });

    expect(document.documentElement.style.getPropertyValue('--emmm-ui-scale')).toBe('1.15');
    expect(document.documentElement.style.getPropertyValue('--emmm-glass-blur-scale')).toBe('0.40');
    expect(document.documentElement.getAttribute('data-reduce-motion')).toBe('true');
    expect(getReduceMotionOverride()).toBe(true);
    expect(getGlassBlurIntensity()).toBe(0.4);
    expect(listener).toHaveBeenCalledOnce();

    unsub();
  });
});
