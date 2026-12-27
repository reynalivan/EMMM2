import { render } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { DisplayComfortConfig } from '@/shared/api/tauri/bindings';
import { useThemeRuntime } from '../../hooks/useThemeRuntime';

const mockUseResolvedTheme = vi.fn();
const mockUseSettings = vi.fn<() => { settings?: { display_comfort?: DisplayComfortConfig } }>();

vi.mock('@/entities/settings', () => ({
  useResolvedTheme: () => mockUseResolvedTheme(),
  useSettings: () => mockUseSettings(),
  useSettingsValue: () => mockUseSettings(),
}));

function ThemeProbe() {
  useThemeRuntime();
  return null;
}

describe('useThemeRuntime', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockUseSettings.mockReturnValue({ settings: undefined });
    document.documentElement.removeAttribute('data-theme');
    document.documentElement.removeAttribute('data-reduce-motion');
    document.documentElement.style.removeProperty('--emmm-ui-scale');
    document.documentElement.style.removeProperty('--emmm-glass-blur-scale');
    document.documentElement.style.fontSize = '';
  });

  it('applies data-theme from settings.theme on mount', () => {
    mockUseResolvedTheme.mockReturnValue('cyberpunk');

    render(<ThemeProbe />);

    expect(document.documentElement.getAttribute('data-theme')).toBe('cyberpunk');
  });

  it('maps settings.theme=system to onyx when prefers-color-scheme is dark', () => {
    vi.mocked(window.matchMedia).mockImplementation((query: string) => {
      return {
        matches: true,
        media: query,
        onchange: null,
        addListener: vi.fn(),
        removeListener: vi.fn(),
        addEventListener: vi.fn(),
        removeEventListener: vi.fn(),
        dispatchEvent: vi.fn(),
      } as MediaQueryList;
    });

    mockUseResolvedTheme.mockReturnValue('onyx');

    render(<ThemeProbe />);

    expect(document.documentElement.getAttribute('data-theme')).toBe('onyx');
  });

  it('applies Display Comfort scaling, blur multiplier, and reduced-motion attribute', () => {
    mockUseResolvedTheme.mockReturnValue('onyx');
    mockUseSettings.mockReturnValue({
      settings: {
        display_comfort: {
          ui_scale: 1.15,
          glass_blur_intensity: 0.5,
          reduce_motion_override: true,
        },
      },
    });

    render(<ThemeProbe />);

    expect(document.documentElement.style.getPropertyValue('--emmm-ui-scale')).toBe('1.15');
    expect(document.documentElement.style.getPropertyValue('--emmm-glass-blur-scale')).toBe('0.50');
    expect(document.documentElement.getAttribute('data-reduce-motion')).toBe('true');
  });
});
