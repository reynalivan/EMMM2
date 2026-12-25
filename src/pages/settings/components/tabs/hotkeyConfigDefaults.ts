import type { HotkeyConfig, KeyViewerConfig } from '@/entities/settings';

export const DEFAULT_HOTKEYS: HotkeyConfig = {
  enabled: true,
  preset_status_overlay_enabled: false,
  game_notification_overlay_enabled: false,
  auto_reload_on_game_focus: false,
  auto_focus_on_manual_reload: false,
  restore_focus_after_reload: true,
  preset_shortcuts: [],
  safe_mode: 'F5',
  next_preset: 'Ctrl+F5',
  prev_preset: 'Shift+F5',
  toggle_overlay: 'F7',
};

export const DEFAULT_KEYVIEWER: KeyViewerConfig = {
  enabled: true,
  overlay_position: 'bottom_left',
  overlay_scale_pct: 92,
  compact_text: true,
  show_cycle_summary: false,
  overlay_aspect_ratio: 'standard_16x9',
  overlay_width_pct: 20,
  overlay_offset_x_pct: 0,
  overlay_offset_y_pct: 0,
  page_next_key: 'VK_NEXT',
  page_prev_key: 'VK_PRIOR',
  overlay_bg_opacity_pct: 92,
  overlay_theme: 'dark_glass',
  render_mode: 'text_only',
};

export type ResolvedHotkeyConfig = Omit<
  HotkeyConfig,
  'safe_mode' | 'next_preset' | 'prev_preset' | 'toggle_overlay'
> & {
  safe_mode: string;
  next_preset: string;
  prev_preset: string;
  toggle_overlay: string;
};

export interface CaptureKeyTarget {
  label: string;
  initialValue: string;
  onApply: (nextValue: string) => void;
}

export function normalizeHotkeys(config?: HotkeyConfig): ResolvedHotkeyConfig {
  return { ...DEFAULT_HOTKEYS, ...config } as ResolvedHotkeyConfig;
}
