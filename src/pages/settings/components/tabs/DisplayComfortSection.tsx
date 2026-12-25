import { useEffect, useRef, useState } from 'react';
import { RotateCcw } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useSettings } from '@/entities/settings';
import type { DisplayComfortConfig } from '@/shared/api/tauri/bindings';
import {
  applyDisplayComfortToRoot,
  DEFAULT_DISPLAY_COMFORT,
  normalizeDisplayComfort,
} from '@/shared/lib/displayComfort';
import { SettingsRow, SettingsSection } from '../SettingsLayout';

/**
 * Accessibility & visual comfort controls (UI scale, frosted glass blur intensity,
 * and manual reduced-motion override) persisted per-app via `setDisplayComfort`.
 */
export function DisplayComfortSection({ embedded = false }: { embedded?: boolean }) {
  const { t } = useTranslation(['settings', 'common']);
  const { settings, setDisplayComfort } = useSettings();
  const saved = normalizeDisplayComfort(settings?.display_comfort);
  const [draft, setDraft] = useState<DisplayComfortConfig>(saved);
  const debounceRef = useRef<number | null>(null);

  const savedUiScale = saved.ui_scale;
  const savedGlassBlur = saved.glass_blur_intensity;
  const savedReduceMotion = saved.reduce_motion_override;

  useEffect(() => {
    setDraft({
      ui_scale: savedUiScale,
      glass_blur_intensity: savedGlassBlur,
      reduce_motion_override: savedReduceMotion,
    });
  }, [savedUiScale, savedGlassBlur, savedReduceMotion]);

  useEffect(() => {
    applyDisplayComfortToRoot(draft);
    return () => {
      applyDisplayComfortToRoot(settings?.display_comfort);
    };
  }, [draft, settings?.display_comfort]);

  useEffect(() => {
    return () => {
      if (debounceRef.current !== null) {
        window.clearTimeout(debounceRef.current);
      }
    };
  }, []);

  const isDefault = Math.abs(draft.ui_scale - DEFAULT_DISPLAY_COMFORT.ui_scale) < 0.001;

  const isPending = setDisplayComfort?.isPending ?? false;

  const commitComfort = (next: DisplayComfortConfig) => {
    if (debounceRef.current !== null) {
      window.clearTimeout(debounceRef.current);
      debounceRef.current = null;
    }
    const normalized = normalizeDisplayComfort(next);
    setDraft(normalized);
    applyDisplayComfortToRoot(normalized);
    setDisplayComfort?.mutate(normalized);
  };

  const scheduleCommit = (next: DisplayComfortConfig) => {
    const normalized = normalizeDisplayComfort(next);
    setDraft(normalized);
    if (debounceRef.current !== null) {
      window.clearTimeout(debounceRef.current);
    }
    debounceRef.current = window.setTimeout(() => {
      debounceRef.current = null;
      setDisplayComfort?.mutate(normalized);
    }, 250);
  };

  const scaleRow = (
    <SettingsRow
      label={
        <label htmlFor="comfort-ui-scale">
          {t('settings:general.comfort.ui_scale', 'Interface scale')}{' '}
          {`(${Math.round(draft.ui_scale * 100)}%)`}
        </label>
      }
      description={t(
        'settings:general.comfort.ui_scale_desc',
        'Scales root typography and spacing proportionally from 85% to 125%.',
      )}
      control={
        <div className="flex items-center gap-2">
          {embedded && !isDefault && (
            <button
              type="button"
              className="btn btn-ghost btn-xs gap-1"
              disabled={isPending || !settings}
              onClick={() => commitComfort(DEFAULT_DISPLAY_COMFORT)}
            >
              <RotateCcw size={13} aria-hidden="true" />
              {t('settings:general.comfort.reset', 'Reset')}
            </button>
          )}
          <input
            id="comfort-ui-scale"
            type="range"
            min={0.85}
            max={1.25}
            step={0.05}
            value={draft.ui_scale}
            disabled={!settings || isPending}
            className="range range-primary range-xs w-44"
            onChange={(event) => scheduleCommit({ ...draft, ui_scale: Number(event.target.value) })}
          />
        </div>
      }
    />
  );

  if (embedded) {
    return scaleRow;
  }

  return (
    <SettingsSection
      id="display-comfort-heading"
      title={t('settings:general.comfort.title', 'Display')}
      description="Adjust root interface scaling for comfortable reading."
      action={
        <div className="flex items-center gap-2">
          {!isDefault && (
            <button
              type="button"
              className="btn btn-ghost btn-xs gap-1"
              disabled={isPending || !settings}
              onClick={() => commitComfort(DEFAULT_DISPLAY_COMFORT)}
            >
              <RotateCcw size={13} aria-hidden="true" />
              {t('settings:general.comfort.reset', 'Reset')}
            </button>
          )}
        </div>
      }
    >
      {scaleRow}
    </SettingsSection>
  );
}
