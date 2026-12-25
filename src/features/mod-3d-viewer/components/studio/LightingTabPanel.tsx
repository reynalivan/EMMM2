import { useTranslation } from 'react-i18next';
import {
  applyLightingPreset,
  LIGHTING_PRESET_IDS,
  type LightingPresetId,
  type Mod3dLightingConfig,
} from '../../model/lightingConfig';

const PRESET_LABEL_KEY: Record<LightingPresetId, string> = {
  studio: 'preview:studio3d.preset_studio',
  outdoor: 'preview:studio3d.preset_outdoor',
  sunset: 'preview:studio3d.preset_sunset',
  night: 'preview:studio3d.preset_night',
};

interface LightingTabPanelProps {
  config: Mod3dLightingConfig;
  onUpdate: (next: Mod3dLightingConfig) => void;
  onPatch: <K extends keyof Mod3dLightingConfig>(key: K, value: Mod3dLightingConfig[K]) => void;
}

export function LightingTabPanel({ config, onUpdate, onPatch }: LightingTabPanelProps) {
  const { t } = useTranslation(['preview']);

  return (
    <>
      <div className="flex flex-col gap-1.5">
        <span className="font-medium text-base-content/80">{t('preview:studio3d.preset')}</span>
        <div className="grid grid-cols-2 gap-1">
          {LIGHTING_PRESET_IDS.map((presetId) => (
            <button
              key={presetId}
              type="button"
              className={`btn btn-xs ${
                config.preset === presetId
                  ? 'btn-primary'
                  : 'btn-ghost border border-base-content/10'
              }`}
              aria-pressed={config.preset === presetId}
              onClick={() => onUpdate(applyLightingPreset(config, presetId))}
            >
              {t(PRESET_LABEL_KEY[presetId])}
            </button>
          ))}
        </div>
      </div>

      <div className="divider my-0" />

      <label className="flex flex-col gap-1">
        <span className="flex justify-between">
          <span>{t('preview:studio3d.key_light_intensity')}</span>
          <span className="tabular-nums opacity-70">{config.keyLightIntensity.toFixed(2)}</span>
        </span>
        <input
          type="range"
          min={0}
          max={1.5}
          step={0.05}
          value={config.keyLightIntensity}
          className="range range-xs range-primary"
          onChange={(e) => onPatch('keyLightIntensity', Number(e.target.value))}
        />
      </label>

      <label className="flex flex-col gap-1">
        <span className="flex justify-between">
          <span>{t('preview:studio3d.key_light_azimuth')}</span>
          <span className="tabular-nums opacity-70">{config.keyLightAzimuthDeg}°</span>
        </span>
        <input
          type="range"
          min={-180}
          max={180}
          step={5}
          value={config.keyLightAzimuthDeg}
          className="range range-xs"
          onChange={(e) => onPatch('keyLightAzimuthDeg', Number(e.target.value))}
        />
      </label>

      <label className="flex flex-col gap-1">
        <span className="flex justify-between">
          <span>{t('preview:studio3d.key_light_elevation')}</span>
          <span className="tabular-nums opacity-70">{config.keyLightElevationDeg}°</span>
        </span>
        <input
          type="range"
          min={5}
          max={85}
          step={1}
          value={config.keyLightElevationDeg}
          className="range range-xs"
          onChange={(e) => onPatch('keyLightElevationDeg', Number(e.target.value))}
        />
      </label>

      <div className="divider my-0" />

      <label className="flex cursor-pointer items-center justify-between">
        <span>{t('preview:studio3d.toon_shadows')}</span>
        <input
          type="checkbox"
          className="toggle toggle-xs toggle-primary"
          checked={config.toonShadows}
          onChange={(e) => onPatch('toonShadows', e.target.checked)}
        />
      </label>
    </>
  );
}
