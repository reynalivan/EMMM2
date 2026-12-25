import { useTranslation } from 'react-i18next';
import type { UpdateCarryoverOptions } from '@/shared/api/tauri/bindings';

interface CarryoverOptionsControlProps {
  value: UpdateCarryoverOptions;
  onChange: (next: UpdateCarryoverOptions) => void;
  disabled?: boolean;
  labelPrefix?: 'discover:updates.carryover' | 'preview:mod_updates.carryover';
  variant?: 'inline' | 'stacked';
  className?: string;
}

const CARRYOVER_FIELDS: ReadonlyArray<keyof UpdateCarryoverOptions> = [
  'preserve_info_json',
  'preserve_custom_preview',
  'preserve_ini_keybinds',
];

export function CarryoverOptionsControl({
  value,
  onChange,
  disabled = false,
  labelPrefix = 'preview:mod_updates.carryover',
  variant = 'inline',
  className,
}: CarryoverOptionsControlProps) {
  const { t } = useTranslation(['preview', 'discover']);

  return (
    <div
      className={
        className ??
        (variant === 'stacked'
          ? 'space-y-1.5 text-xs'
          : 'flex flex-wrap items-center gap-3 pt-0.5 text-[11px] text-base-content/75')
      }
    >
      {CARRYOVER_FIELDS.map((field) => (
        <label key={field} className="inline-flex cursor-pointer items-center gap-1.5">
          <input
            type="checkbox"
            className="checkbox checkbox-xs"
            checked={value[field]}
            disabled={disabled}
            onChange={(e) => onChange({ ...value, [field]: e.target.checked })}
          />
          <span>{t(`${labelPrefix}.${field}`)}</span>
        </label>
      ))}
    </div>
  );
}
