import { useTranslation } from 'react-i18next';
import type { ModPreferenceVarDto } from '@/shared/api/tauri/bindings';
import { formatKeyDisplay } from '@/shared/lib/formatKeyToken';

interface PreferenceVariableRowProps {
  variable: ModPreferenceVarDto;
  value: string;
  disabled: boolean;
  onChange: (nextValue: string) => void;
}

export function PreferenceVariableRow({
  variable,
  value,
  disabled,
  onChange,
}: PreferenceVariableRowProps) {
  const { t } = useTranslation(['preview']);

  const techTooltip = `${variable.var_name} · ${t('preview:preferences.default_val', { val: variable.default_value })}`;
  const formattedKey = variable.key_binding ? formatKeyDisplay(variable.key_binding) : null;

  return (
    <div className="flex items-center justify-between gap-2 text-xs">
      <div className="min-w-0 flex-1" title={techTooltip}>
        <div className="flex flex-wrap items-center gap-1.5">
          <span className="truncate font-medium text-base-content">{variable.display_label}</span>
          {formattedKey && (
            <kbd
              className="kbd kbd-xs font-mono text-[10px]"
              title={variable.key_binding ?? undefined}
            >
              {formattedKey}
            </kbd>
          )}
          {!variable.is_persisted && variable.can_auto_persist ? (
            <span className="badge badge-warning badge-xs">
              {t('preview:preferences.resets_badge')}
            </span>
          ) : variable.frame_reset_detected ? (
            <span className="badge badge-ghost badge-xs">
              {t('preview:preferences.frame_locked_badge')}
            </span>
          ) : (
            variable.is_dirty_in_user_ini && (
              <span className="badge badge-info badge-xs">
                {t('preview:preferences.modified_badge')}
              </span>
            )
          )}
        </div>
      </div>

      {variable.control_kind === 'toggle' ? (
        <input
          type="checkbox"
          className="toggle toggle-primary toggle-xs"
          aria-label={variable.display_label}
          disabled={disabled}
          checked={value === '1' || value.toLowerCase() === 'true'}
          onChange={(e) => onChange(e.target.checked ? '1' : '0')}
        />
      ) : variable.control_kind === 'cycle' && variable.allowed_options.length > 0 ? (
        <select
          className="select select-bordered select-xs w-36 max-w-[48%] shrink-0 truncate pr-7 font-mono text-[11px]"
          aria-label={variable.display_label}
          title={variable.allowed_options.find((opt) => opt.value === value)?.label || value}
          disabled={disabled}
          value={value}
          onChange={(e) => onChange(e.target.value)}
        >
          {!variable.allowed_options.some((opt) => opt.value === value) && (
            <option value={value}>{value}</option>
          )}
          {variable.allowed_options.map((opt) => (
            <option key={opt.value} value={opt.value} title={opt.value}>
              {opt.label || opt.value}
            </option>
          ))}
        </select>
      ) : (
        <input
          type={variable.control_kind === 'number' ? 'number' : 'text'}
          className="input input-bordered input-xs w-28 font-mono"
          aria-label={variable.display_label}
          disabled={disabled}
          value={value}
          onChange={(e) => onChange(e.target.value)}
        />
      )}
    </div>
  );
}
