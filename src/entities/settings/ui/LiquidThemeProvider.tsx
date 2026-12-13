import { useMemo, type ReactNode } from 'react';
import { LiquidThemeContext } from '@/shared/ui/liquid/liquidTheme';
import { BUILTIN_THEMES } from '@/shared/lib/themeOptions';
import { useCustomTheme } from '../api/useCustomThemes';
import { useResolvedTheme } from '../api/useResolvedTheme';

export function LiquidThemeProvider({ children }: { children: ReactNode }) {
  const theme = useResolvedTheme();
  const isBuiltin = BUILTIN_THEMES.some((builtin) => builtin === theme);
  const { data: customTheme } = useCustomTheme(isBuiltin ? null : theme);
  const value = useMemo(() => ({ theme, customTheme }), [customTheme, theme]);

  return <LiquidThemeContext.Provider value={value}>{children}</LiquidThemeContext.Provider>;
}
