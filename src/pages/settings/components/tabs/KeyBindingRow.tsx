import type { KeyboardEvent } from 'react';
import { Keyboard } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { formatOsShortcutFromKeyEvent } from '@/shared/lib/keybindLabels';

interface KeyBindingRowProps {
  label: string;
  hint?: string;
  value: string;
  defaultValue: string;
  disabled?: boolean;
  recordOnKeyDown?: boolean;
  onChange: (value: string) => void;
  onCapture?: () => void;
}

export function KeyBindingRow({
  label,
  hint,
  value,
  defaultValue,
  disabled,
  recordOnKeyDown = false,
  onChange,
  onCapture,
}: KeyBindingRowProps) {
  const { t } = useTranslation(['settings', 'common']);

  const handleKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (!recordOnKeyDown) return;
    const combo = formatOsShortcutFromKeyEvent(event);
    if (!combo) return;
    event.preventDefault();
    onChange(combo);
  };

  return (
    <div className="flex items-center justify-between gap-4 border-b border-base-300/70 py-2.5 last:border-0">
      <div className="min-w-0">
        <label className="text-sm font-medium">{label}</label>
        {hint && <span className="ml-2 text-xs text-base-content/55">({hint})</span>}
      </div>
      <div className="flex items-center gap-1.5">
        <input
          aria-label={label}
          type="text"
          className="input input-bordered input-sm w-32 text-center font-mono"
          value={value}
          onKeyDown={handleKeyDown}
          onChange={(event) => onChange(event.target.value)}
          placeholder={defaultValue}
          disabled={disabled}
        />
        {onCapture && (
          <button
            type="button"
            className="btn btn-ghost btn-xs btn-square text-base-content/60 hover:text-primary"
            onClick={onCapture}
            title={t('settings:hotkeys.capture_key')}
            aria-label={`${t('settings:hotkeys.capture_key')}: ${label}`}
            disabled={disabled}
          >
            <Keyboard size={14} aria-hidden="true" />
          </button>
        )}
        {value !== defaultValue && (
          <button
            type="button"
            className="btn btn-ghost btn-xs text-base-content/60 hover:text-primary"
            onClick={() => onChange(defaultValue)}
            title={t('settings:hotkeys.reset_tip')}
            disabled={disabled}
          >
            ↺
          </button>
        )}
      </div>
    </div>
  );
}
