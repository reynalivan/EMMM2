import { AlignLeft, LayoutGrid } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { KeyViewerConfig } from '@/entities/settings';
import type { KeyViewerOverlayTheme, KeyViewerRenderMode } from '@/shared/api/tauri/bindings.gen';
import { SettingsSection } from '../SettingsLayout';
import {
  DEFAULT_HOTKEYS,
  type CaptureKeyTarget,
  type ResolvedHotkeyConfig,
} from './hotkeyConfigDefaults';
import { KeyBindingRow } from './KeyBindingRow';
import { KeyViewerPositionCanvas } from './KeyViewerPositionCanvas';

interface KeyViewerSettingsSectionProps {
  draftHotkeys: ResolvedHotkeyConfig;
  draftKeyviewer: KeyViewerConfig;
  isSaving: boolean;
  onUpdateHotkey: (patch: Partial<ResolvedHotkeyConfig>) => void;
  onUpdateKeyviewer: (patch: Partial<KeyViewerConfig>) => void;
  onToggleEnabled: () => void;
  onCapture: (target: CaptureKeyTarget) => void;
}

const RENDER_MODES: Array<{
  value: KeyViewerRenderMode;
  icon: typeof AlignLeft;
  hint: string;
}> = [
  {
    value: 'text_only',
    icon: AlignLeft,
    hint: 'Compact plain-text keybind list.',
  },
  {
    value: 'card_image',
    icon: LayoutGrid,
    hint: 'Stylized card overlay with keycaps.',
  },
];

const THEME_SWATCHES: Record<KeyViewerOverlayTheme, string> = {
  dark_glass: 'bg-neutral border-base-content/30',
  light_glass: 'bg-base-100 border-base-content/30',
  amber_contrast: 'bg-warning border-warning/60',
};

const THEME_OPTIONS: KeyViewerOverlayTheme[] = ['dark_glass', 'light_glass', 'amber_contrast'];

export function KeyViewerSettingsSection({
  draftHotkeys,
  draftKeyviewer,
  isSaving,
  onUpdateHotkey,
  onUpdateKeyviewer,
  onToggleEnabled,
  onCapture,
}: KeyViewerSettingsSectionProps) {
  const { t } = useTranslation(['settings', 'common']);
  const controlsDisabled = isSaving || !draftKeyviewer.enabled;
  const activeMode = draftKeyviewer.render_mode ?? 'text_only';
  const activeTheme = draftKeyviewer.overlay_theme ?? 'dark_glass';

  return (
    <SettingsSection
      id="keyviewer-settings-heading"
      title={t('settings:hotkeys.viewer_title')}
      description={t('settings:hotkeys.viewer_desc', { key: draftHotkeys.toggle_overlay })}
      action={
        <div className="form-control">
          <label className="label cursor-pointer gap-3">
            <span className="label-text font-medium">{t('settings:hotkeys.overlay_enabled')}</span>
            <input
              type="checkbox"
              className="toggle toggle-secondary toggle-sm"
              checked={draftKeyviewer.enabled}
              onChange={onToggleEnabled}
              disabled={isSaving}
            />
          </label>
        </div>
      }
    >
      <KeyBindingRow
        label={t('settings:hotkeys.labels.toggle_overlay')}
        value={draftHotkeys.toggle_overlay}
        defaultValue={DEFAULT_HOTKEYS.toggle_overlay ?? 'F7'}
        disabled={controlsDisabled}
        onChange={(value) => onUpdateHotkey({ toggle_overlay: value })}
        onCapture={() =>
          onCapture({
            label: t('settings:hotkeys.labels.toggle_overlay'),
            initialValue: draftHotkeys.toggle_overlay,
            onApply: (val) => onUpdateHotkey({ toggle_overlay: val }),
          })
        }
      />

      <div className="my-4 space-y-4 rounded-xl border border-base-content/10 bg-base-200/25 p-4">
        <div className="space-y-2">
          <p className="text-sm font-medium text-base-content">
            {t('settings:hotkeys.render_mode')}
          </p>
          <div
            role="radiogroup"
            aria-label={t('settings:hotkeys.render_mode')}
            className="grid grid-cols-1 gap-2.5 sm:grid-cols-2"
          >
            {RENDER_MODES.map(({ value, icon: Icon, hint }) => {
              const selected = activeMode === value;
              return (
                <button
                  key={value}
                  type="button"
                  role="radio"
                  aria-checked={selected}
                  disabled={controlsDisabled}
                  onClick={() => onUpdateKeyviewer({ render_mode: value })}
                  className={`flex items-start gap-3 rounded-lg border p-3 text-left transition-colors disabled:cursor-not-allowed disabled:opacity-50 ${
                    selected
                      ? 'border-primary bg-primary/10 text-base-content'
                      : 'border-base-content/10 bg-base-100/60 text-base-content/80 hover:border-base-content/25 hover:bg-base-100'
                  }`}
                >
                  <span
                    className={`mt-0.5 flex h-8 w-8 shrink-0 items-center justify-center rounded-md ${
                      selected
                        ? 'bg-primary text-primary-content'
                        : 'bg-base-200 text-base-content/70'
                    }`}
                  >
                    <Icon size={16} aria-hidden="true" />
                  </span>
                  <span className="min-w-0">
                    <span className="block text-sm font-medium">
                      {t(`settings:hotkeys.render_modes.${value}`)}
                    </span>
                    <span className="mt-0.5 block text-xs text-base-content/60">{hint}</span>
                  </span>
                </button>
              );
            })}
          </div>
        </div>

        <div className="flex flex-wrap items-center justify-between gap-3 border-t border-base-content/10 pt-3">
          <span className="text-sm font-medium text-base-content">
            {t('settings:general.appearance.theme_select', 'Theme')}
          </span>
          <div
            role="radiogroup"
            aria-label={t('settings:general.appearance.theme_select', 'Theme')}
            className="flex flex-wrap items-center gap-1.5"
          >
            {THEME_OPTIONS.map((themeValue) => {
              const selected = activeTheme === themeValue;
              return (
                <button
                  key={themeValue}
                  type="button"
                  role="radio"
                  aria-checked={selected}
                  disabled={controlsDisabled}
                  onClick={() => onUpdateKeyviewer({ overlay_theme: themeValue })}
                  className={`btn btn-xs h-7 gap-1.5 rounded-md border font-medium transition-colors ${
                    selected
                      ? 'border-primary bg-primary/15 text-base-content'
                      : 'border-base-content/15 bg-base-100/60 text-base-content/75 hover:border-base-content/30'
                  }`}
                >
                  <span
                    aria-hidden="true"
                    className={`h-2.5 w-2.5 rounded-full border ${THEME_SWATCHES[themeValue]}`}
                  />
                  {t(`settings:hotkeys.overlay_themes.${themeValue}`)}
                </button>
              );
            })}
          </div>
        </div>
      </div>

      <KeyViewerPositionCanvas
        position={draftKeyviewer.overlay_position ?? 'bottom_left'}
        aspectRatio={draftKeyviewer.overlay_aspect_ratio ?? 'standard_16x9'}
        widthPct={draftKeyviewer.overlay_width_pct ?? 20}
        offsetXPct={draftKeyviewer.overlay_offset_x_pct ?? 0}
        offsetYPct={draftKeyviewer.overlay_offset_y_pct ?? 0}
        scalePct={draftKeyviewer.overlay_scale_pct ?? 92}
        bgOpacityPct={draftKeyviewer.overlay_bg_opacity_pct ?? 92}
        overlayTheme={activeTheme}
        renderMode={activeMode}
        toggleKey={draftHotkeys.toggle_overlay}
        showStatusBanner={Boolean(draftHotkeys.preset_status_overlay_enabled)}
        disabled={controlsDisabled}
        onPositionPresetChange={(overlay_position) =>
          onUpdateKeyviewer({
            overlay_position,
            overlay_offset_x_pct: 0,
            overlay_offset_y_pct: 0,
          })
        }
        onOffsetChange={(overlay_offset_x_pct, overlay_offset_y_pct) =>
          onUpdateKeyviewer({ overlay_offset_x_pct, overlay_offset_y_pct })
        }
        onResetOffsets={() =>
          onUpdateKeyviewer({ overlay_offset_x_pct: 0, overlay_offset_y_pct: 0 })
        }
      />

      <div className="mt-3 rounded-box border border-base-300 bg-base-200/40 p-3">
        <label className="label cursor-pointer justify-between gap-2 py-1">
          <span className="label-text text-xs">
            {t('settings:keyviewer.active_guard_label', 'Show only on active character')}
          </span>
          <input
            type="checkbox"
            className="toggle toggle-primary toggle-xs"
            checked={Boolean(draftKeyviewer.active_guard_enabled)}
            disabled={controlsDisabled}
            onChange={(e) =>
              onUpdateKeyviewer({
                active_guard_enabled: e.target.checked,
                reset_active_on_present: false,
              })
            }
          />
        </label>
      </div>
    </SettingsSection>
  );
}
