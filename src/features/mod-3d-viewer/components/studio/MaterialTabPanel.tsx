import { useTranslation } from 'react-i18next';
import type { Mod3dLightingConfig, WireframeMode } from '../../model/lightingConfig';

const WIREFRAME_MODES: Array<{ value: WireframeMode; labelKey: string }> = [
  { value: 'fill', labelKey: 'preview:studio3d.wireframe_fill' },
  { value: 'wireframe', labelKey: 'preview:studio3d.wireframe_wire' },
  { value: 'overlay', labelKey: 'preview:studio3d.wireframe_overlay' },
];

interface MaterialTabPanelProps {
  config: Mod3dLightingConfig;
  hasEmissionMap: boolean;
  onUpdate: (next: Mod3dLightingConfig) => void;
  onPatch: <K extends keyof Mod3dLightingConfig>(key: K, value: Mod3dLightingConfig[K]) => void;
}

export function MaterialTabPanel({
  config,
  hasEmissionMap,
  onUpdate,
  onPatch,
}: MaterialTabPanelProps) {
  const { t } = useTranslation(['preview']);

  return (
    <>
      <label className="flex cursor-pointer items-center justify-between">
        <span>{t('preview:studio3d.glossy_materials')}</span>
        <input
          type="checkbox"
          className="toggle toggle-xs"
          checked={config.glossyMaterials}
          onChange={(e) => onPatch('glossyMaterials', e.target.checked)}
        />
      </label>

      <label className="flex cursor-pointer items-center justify-between">
        <span>{t('preview:studio3d.double_sided')}</span>
        <input
          type="checkbox"
          className="toggle toggle-xs"
          checked={config.doubleSided}
          onChange={(e) => onPatch('doubleSided', e.target.checked)}
        />
      </label>

      <label className="flex cursor-pointer items-center justify-between">
        <span>{t('preview:studio3d.alpha_cutout')}</span>
        <input
          type="checkbox"
          className="toggle toggle-xs"
          checked={config.alphaCutout}
          onChange={(e) => onPatch('alphaCutout', e.target.checked)}
        />
      </label>

      {hasEmissionMap && (
        <label className="flex cursor-pointer items-center justify-between">
          <span>{t('preview:studio3d.emission_bloom')}</span>
          <input
            type="checkbox"
            className="toggle toggle-xs"
            checked={config.emissionBloom}
            onChange={(e) => onPatch('emissionBloom', e.target.checked)}
          />
        </label>
      )}

      <details className="rounded-md border border-base-content/10 bg-base-100/50 p-2">
        <summary className="cursor-pointer select-none font-medium text-base-content/75">
          {t('preview:studio3d.advanced_debug')}
        </summary>
        <div className="mt-2.5 flex flex-col gap-2.5">
          <div className="flex flex-col gap-1">
            <span className="text-base-content/70">{t('preview:studio3d.wireframe')}</span>
            <div className="grid grid-cols-3 gap-1">
              {WIREFRAME_MODES.map((option) => (
                <button
                  key={option.value}
                  type="button"
                  aria-pressed={config.wireframeMode === option.value}
                  className={`btn btn-xs ${
                    config.wireframeMode === option.value
                      ? 'btn-primary'
                      : 'btn-ghost border border-base-content/10'
                  }`}
                  onClick={() =>
                    onUpdate({
                      ...config,
                      wireframeMode: option.value,
                      wireframe: option.value === 'wireframe',
                    })
                  }
                >
                  {t(option.labelKey)}
                </button>
              ))}
            </div>
          </div>

          <label className="flex cursor-pointer items-center justify-between">
            <span>{t('preview:studio3d.renormal')}</span>
            <input
              type="checkbox"
              className="toggle toggle-xs"
              checked={config.recomputeNormals}
              onChange={(e) => onPatch('recomputeNormals', e.target.checked)}
            />
          </label>
        </div>
      </details>
    </>
  );
}
