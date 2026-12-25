import { Eye, EyeOff } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { Mod3dToggleOption } from '@/shared/api/tauri/bindings';
import { buildDefaultToggleVars } from '../../engine/conditionEval';
import type { ParsedMeshInput } from '../../engine/webGpuEngine';

interface TogglesTabPanelProps {
  toggles: Mod3dToggleOption[];
  toggleVars: Record<string, number>;
  onApplyToggleVars: (next: Record<string, number>) => void;
}

export function TogglesTabPanel({ toggles, toggleVars, onApplyToggleVars }: TogglesTabPanelProps) {
  const { t } = useTranslation(['preview']);

  return (
    <div className="flex flex-col gap-2">
      <div className="flex items-center justify-between">
        <span className="font-medium text-base-content/80">
          {t('preview:studio3d.tab_toggles')}
        </span>
        <button
          type="button"
          className="btn btn-ghost btn-xs h-5 min-h-5 px-1.5 text-[10px]"
          onClick={() => onApplyToggleVars(buildDefaultToggleVars(toggles))}
        >
          {t('preview:studio3d.toggles_reset')}
        </button>
      </div>
      <div className="flex flex-col gap-2">
        {toggles.map((toggle) => {
          const activeVal = toggleVars[toggle.var_name] ?? toggle.default_value;
          return (
            <div
              key={toggle.var_name}
              className="flex flex-col gap-1.5 rounded-md border border-base-content/10 bg-base-100/60 p-2"
            >
              <div className="flex items-center justify-between gap-1.5">
                <span className="truncate font-medium text-base-content/85">{toggle.label}</span>
                {toggle.key && (
                  <span
                    className="badge badge-outline badge-xs shrink-0 font-mono"
                    title={t('preview:studio3d.toggle_key_hint', { key: toggle.key })}
                  >
                    {toggle.key}
                  </span>
                )}
              </div>
              <div className="flex flex-wrap gap-1">
                {toggle.values.map((val) => (
                  <button
                    key={val}
                    type="button"
                    aria-pressed={activeVal === val}
                    className={`btn btn-xs h-6 min-h-6 tabular-nums ${
                      activeVal === val ? 'btn-primary' : 'btn-ghost border border-base-content/15'
                    }`}
                    onClick={() =>
                      onApplyToggleVars({
                        ...toggleVars,
                        [toggle.var_name]: val,
                      })
                    }
                  >
                    {val}
                  </button>
                ))}
              </div>
            </div>
          );
        })}
      </div>
    </div>
  );
}

interface PartsTabPanelProps {
  meshes: ParsedMeshInput[];
  hiddenCount: number;
  effectiveHiddenDrawIds: ReadonlySet<string>;
  onResetHidden: () => void;
  onToggleHidden: (id: string) => void;
}

export function PartsTabPanel({
  meshes,
  hiddenCount,
  effectiveHiddenDrawIds,
  onResetHidden,
  onToggleHidden,
}: PartsTabPanelProps) {
  const { t } = useTranslation(['preview']);

  return (
    <div className="flex flex-col gap-1.5">
      <div className="flex items-center justify-between">
        <span className="font-medium text-base-content/80">{t('preview:studio3d.submeshes')}</span>
        {hiddenCount > 0 && (
          <button
            type="button"
            className="btn btn-ghost btn-xs h-5 min-h-5 px-1.5 text-[10px]"
            onClick={onResetHidden}
          >
            {t('preview:studio3d.show_all_parts')}
          </button>
        )}
      </div>
      <div className="flex flex-col gap-1 rounded-md border border-base-content/10 bg-base-100/60 p-1.5">
        {meshes.map((mesh, index) => {
          const drawId = mesh.id ?? `draw-${index}`;
          const drawLabel = mesh.label ?? `Draw ${index + 1}`;
          const hidden = effectiveHiddenDrawIds.has(drawId);
          return (
            <button
              key={drawId}
              type="button"
              className={`flex items-center justify-between rounded px-1.5 py-1 text-left text-[11px] transition-colors ${
                hidden
                  ? 'text-base-content/40 hover:bg-base-content/5'
                  : 'text-base-content/85 hover:bg-base-content/10'
              }`}
              aria-pressed={!hidden}
              onClick={() => onToggleHidden(drawId)}
            >
              <span className="truncate">{drawLabel}</span>
              {hidden ? (
                <EyeOff size={12} className="shrink-0 opacity-60" aria-hidden="true" />
              ) : (
                <Eye size={12} className="shrink-0 text-primary" aria-hidden="true" />
              )}
            </button>
          );
        })}
      </div>
    </div>
  );
}
