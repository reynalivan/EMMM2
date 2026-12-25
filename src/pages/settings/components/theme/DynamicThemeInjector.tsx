import React, { useEffect } from 'react';
import { convertFileSrc } from '@tauri-apps/api/core';
import { useCustomTheme, useResolvedTheme } from '@/entities/settings';
import { type CustomTheme } from '../../../../shared/api/tauri/bindings';
import { BUILTIN_THEMES } from '@/shared/lib/themeOptions';
import { sanitizeThemeCssValue } from './sanitizeThemeCss';

/**
 * DynamicThemeInjector
 *
 * Injects custom CSS variables into the document head when a non-builtin theme is selected.
 */
export const DynamicThemeInjector: React.FC = () => {
  const theme = useResolvedTheme();
  const isBuiltin = BUILTIN_THEMES.some((builtin) => builtin === theme);
  const { data: customTheme, isError } = useCustomTheme(isBuiltin ? null : theme);

  useEffect(() => {
    const existingStyle = document.getElementById('dynamic-theme-style');

    if (isBuiltin || isError) {
      if (isError) {
        console.error(`[DynamicTheme] Failed to load custom theme "${theme}"`);
      }
      if (existingStyle) {
        existingStyle.textContent = '';
      }
      return;
    }

    if (!customTheme) {
      return;
    }

    let styleTag = existingStyle as HTMLStyleElement | null;
    if (!styleTag) {
      styleTag = document.createElement('style');
      styleTag.id = 'dynamic-theme-style';
      document.head.appendChild(styleTag);
    }
    styleTag.textContent = generateThemeCss(customTheme);
  }, [customTheme, isBuiltin, isError, theme]);

  return null;
};

const SAFE_CSS_VAR_KEY_RE = /^[a-z0-9-]+$/i;

function escapeThemeSelector(id: string): string {
  return id.replace(/["\\]/g, '\\$&');
}

/**
 * Generates CSS variable overrides for a custom theme.
 * Reuses the same semantic variable names defined in App.css.
 */
function generateThemeCss(theme: CustomTheme): string {
  const { id, config } = theme;
  let css = `[data-theme="${escapeThemeSelector(id)}"] {\n`;

  // Custom Color Overrides
  if (config.colors) {
    for (const [key, value] of Object.entries(config.colors)) {
      if (!SAFE_CSS_VAR_KEY_RE.test(key)) continue;
      const safeValue = sanitizeThemeCssValue(value);
      if (safeValue) {
        css += `  --color-${key}: ${safeValue};\n`;
      }
    }
  }

  // Glass Overrides
  if (config.glass) {
    const safeBg = sanitizeThemeCssValue(config.glass.bg);
    const safeBorder = sanitizeThemeCssValue(config.glass.border);
    if (safeBg) css += `  --glass-bg: ${safeBg};\n`;
    if (safeBorder) css += `  --glass-border: ${safeBorder};\n`;
  }

  // Default Glass behavior if missing
  if (!sanitizeThemeCssValue(config.glass?.bg)) {
    // Fallback: semi-transparent base-100
    css += `  --glass-bg: color-mix(in srgb, var(--color-base-100) 40%, transparent);\n`;
  }

  // QuickLiquid consumes a comma-separated RGB triplet; role-level tints are
  // resolved by the shared wrapper at render time.
  const baseTint = hexToRgb(config.colors?.['base-100']);
  if (baseTint) {
    css += `  --liquid-tint-rgb: ${baseTint};\n`;
  }

  const { background } = config;
  const safeDim = Number.isFinite(background.dim_opacity)
    ? Math.max(0, Math.min(1, background.dim_opacity))
    : 0;
  css += `  --theme-shell-dim-opacity: ${safeDim};\n`;
  if (background.kind === 'image') {
    const imageUrl = convertFileSrc(background.value).replace(/["\\]/g, '');
    css += `  --theme-shell-background-image: url("${imageUrl}");\n`;
    css += `  --theme-shell-background-color: var(--color-base-100);\n`;
  } else if (background.kind === 'gradient') {
    const safeGradient = sanitizeThemeCssValue(background.value);
    if (safeGradient) {
      css += `  --theme-shell-background-image: ${safeGradient};\n`;
    }
    css += `  --theme-shell-background-color: var(--color-base-100);\n`;
  } else {
    const safeColor = sanitizeThemeCssValue(background.value) ?? 'var(--color-base-100)';
    css += `  --theme-shell-background-image: none;\n`;
    css += `  --theme-shell-background-color: ${safeColor};\n`;
  }

  css += `}\n`;
  return css;
}

function hexToRgb(value: string | undefined): string | null {
  if (!value) return null;
  const hex = value.trim().replace(/^#/, '');
  if (!/^[\da-f]{3}([\da-f]{3})?$/i.test(hex)) return null;

  const normalized = hex.length === 3 ? [...hex].map((channel) => channel + channel).join('') : hex;
  return `${Number.parseInt(normalized.slice(0, 2), 16)}, ${Number.parseInt(normalized.slice(2, 4), 16)}, ${Number.parseInt(normalized.slice(4, 6), 16)}`;
}
