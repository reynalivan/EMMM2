import type { LiquidGlassConfig } from 'quick-liquid';
import { createContext, useContext, useMemo, useSyncExternalStore } from 'react';
import type { CustomTheme, LiquidRoleConfig } from '@/shared/api/tauri/bindings';
import { getGlassBlurIntensity, subscribeDisplayComfort } from '@/shared/lib/displayComfort';
import { usePrefersReducedMotion } from '@/shared/lib/hooks/usePrefersReducedMotion';

export type LiquidRole = 'nav' | 'control' | 'indicator' | 'overlay';

export interface LiquidThemeContextValue {
  theme: string;
  customTheme?: CustomTheme;
}

export const LiquidThemeContext = createContext<LiquidThemeContextValue | null>(null);

const ROLE_CONFIG: Record<LiquidRole, Partial<LiquidGlassConfig>> = {
  nav: {
    material: 'regular',
    tint: 'transparent',
    tintOpacity: 0,
    blur: 24,
    saturation: 1.08,
    refractionStrength: 14,
    bezelWidth: 18,
    chromaticAberration: 0,
    edgeHighlight: 0.12,
    specularStrength: 0.04,
    elevation: 0,
    borderRadius: 0,
    quality: 'high',
  },
  control: {
    material: 'thin',
    blur: 10,
    refractionStrength: 14,
    bezelWidth: 22,
    chromaticAberration: 0.13,
    edgeHighlight: 0.68,
    specularStrength: 0.2,
    quality: 'high',
  },
  indicator: {
    material: 'clear',
    blur: 4,
    refractionStrength: 12,
    bezelWidth: 18,
    chromaticAberration: 0.1,
    edgeHighlight: 0.64,
    specularStrength: 0.16,
    quality: 'high',
  },
  overlay: {
    material: 'regular',
    blur: 24,
    saturation: 1.08,
    tint: 'transparent',
    tintOpacity: 0,
    refractionStrength: 14,
    bezelWidth: 20,
    chromaticAberration: 0,
    edgeHighlight: 0.12,
    specularStrength: 0.04,
    elevation: 0.35,
    borderRadius: 14,
    quality: 'high',
  },
};

function customRoleConfig(
  theme: CustomTheme | undefined,
  role: LiquidRole,
): LiquidRoleConfig | undefined {
  return theme?.config.liquid?.[role] ?? undefined;
}

function toEngineConfig(config: LiquidRoleConfig | undefined): Partial<LiquidGlassConfig> {
  if (!config) return {};

  return {
    material: (config.material ?? undefined) as LiquidGlassConfig['material'],
    tint: resolveLiquidTint(config.tint ?? undefined),
    tintOpacity: config.tint_opacity ?? undefined,
    blur: config.blur ?? undefined,
    refractionStrength: config.refraction_strength ?? undefined,
    bezelWidth: config.bezel_width ?? undefined,
    chromaticAberration: config.chromatic_aberration ?? undefined,
    edgeHighlight: config.edge_highlight ?? undefined,
    specularStrength: config.specular_strength ?? undefined,
    lightAngle: config.light_angle ?? undefined,
    quality: (config.quality ?? undefined) as LiquidGlassConfig['quality'],
    appearance: (config.appearance ?? undefined) as LiquidGlassConfig['appearance'],
  };
}

const RGB_TINT = /^\s*(\d{1,3})\s*,\s*(\d{1,3})\s*,\s*(\d{1,3})\s*$/;

function rgbList(value: string): string | null {
  const match = RGB_TINT.exec(value);
  if (!match) return null;

  const channels = match.slice(1).map(Number);
  return channels.every((channel) => channel <= 255) ? channels.join(', ') : null;
}

const rgbProbeCache = new Map<string, string | null>();
const MAX_RGB_CACHE_ENTRIES = 256;

function computedRgb(value: string): string | null {
  if (typeof document === 'undefined') return null;

  const themeKey = document.documentElement.getAttribute('data-theme') ?? '';
  const cacheKey = `${themeKey}|${value}`;
  if (rgbProbeCache.has(cacheKey)) {
    return rgbProbeCache.get(cacheKey) ?? null;
  }

  const probe = document.createElement('span');
  probe.style.color = value;
  if (!probe.style.color) {
    rgbProbeCache.set(cacheKey, null);
    return null;
  }

  document.body.appendChild(probe);
  const resolved = getComputedStyle(probe).color;
  probe.remove();
  const match = /^rgba?\((\d+),\s*(\d+),\s*(\d+)/.exec(resolved);
  const result = match ? `${match[1]}, ${match[2]}, ${match[3]}` : null;
  if (rgbProbeCache.size >= MAX_RGB_CACHE_ENTRIES) {
    rgbProbeCache.clear();
  }
  rgbProbeCache.set(cacheKey, result);
  return result;
}

/** Converts theme CSS colours to the RGB triplet required by QuickLiquid. */
function resolveLiquidTint(tint?: string): string {
  if (!tint) return 'var(--liquid-tint-rgb)';
  return rgbList(tint) ?? computedRgb(tint) ?? 'var(--liquid-tint-rgb)';
}

function defaultAppearance(theme: string): NonNullable<LiquidGlassConfig['appearance']> {
  if (theme === 'light') return 'light';
  if (theme === 'onyx') return 'dark';
  return 'auto';
}

export function useLiquidThemeConfig(role: LiquidRole): {
  config: Partial<LiquidGlassConfig>;
  prefersReducedMotion: boolean;
} {
  const contextValue = useContext(LiquidThemeContext);
  const theme = contextValue?.theme ?? 'onyx';
  const customTheme = contextValue?.customTheme;
  const prefersReducedMotion = usePrefersReducedMotion();
  const glassBlurScale = useSyncExternalStore(
    subscribeDisplayComfort,
    getGlassBlurIntensity,
    () => 1.0,
  );

  const config = useMemo(() => {
    const overrides = customRoleConfig(customTheme, role);

    const nextConfig: Partial<LiquidGlassConfig> = {
      appearance: defaultAppearance(theme),
      tint: 'transparent',
      tintOpacity: 0,
      lightAngle: -35,
      hoverLighting: !prefersReducedMotion && role !== 'overlay',
      cursorTracking: !prefersReducedMotion && role === 'nav',
      dynamicLighting: !prefersReducedMotion && role === 'nav',
      parallax: false,
      ...ROLE_CONFIG[role],
      ...toEngineConfig(overrides),
    };

    if (typeof nextConfig.blur === 'number') {
      nextConfig.blur = Math.round(nextConfig.blur * glassBlurScale * 10) / 10;
    }

    if (prefersReducedMotion) {
      nextConfig.cursorTracking = false;
      nextConfig.dynamicLighting = false;
      nextConfig.hoverLighting = false;
      nextConfig.parallax = false;
    }

    if (role === 'nav') {
      nextConfig.borderRadius = 0;
      nextConfig.cursorTracking = false;
      nextConfig.dynamicLighting = false;
      nextConfig.hoverLighting = false;
    }

    return nextConfig;
  }, [customTheme, glassBlurScale, prefersReducedMotion, role, theme]);

  return { config, prefersReducedMotion };
}
