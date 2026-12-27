import { useEffect } from 'react';
import { useResolvedTheme, useSettingsValue } from '@/entities/settings';
import { applyDisplayComfortToRoot } from '@/shared/lib/displayComfort';
import { BUILTIN_THEMES } from '../../../shared/lib/themeOptions';

/** Applies the resolved theme and display comfort preferences to the document. */
export function useThemeRuntime() {
  const activeTheme = useResolvedTheme();
  const { settings } = useSettingsValue();

  useEffect(() => {
    // DaisyUI 5 Mechanism: Set data-theme attribute
    document.documentElement.setAttribute('data-theme', activeTheme);

    // Sync CSS class for Tailwind 4 @theme activation
    // Remove all previous builtin theme classes to avoid variable pollution
    BUILTIN_THEMES.forEach((t) => {
      document.documentElement.classList.remove(t);
    });

    // Add current theme class (Tailwind 4 uses this to activate @theme blocks)
    document.documentElement.classList.add(activeTheme);
  }, [activeTheme]);

  useEffect(() => {
    applyDisplayComfortToRoot(settings?.display_comfort);
  }, [settings?.display_comfort]);
}
