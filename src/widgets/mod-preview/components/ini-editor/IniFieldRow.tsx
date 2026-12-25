import { Keyboard, TriangleAlert } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { formatKeybindDisplay } from '../../../../shared/lib/keybindLabels';
import { normalizeKeySignature } from '../../../../shared/lib/keybindingDisplay';
import { canonicalizeKeyBinding, type KeyBindEditableField } from '../../utils/previewPanelUtils';

interface IniFieldRowProps {
  field: KeyBindEditableField;
  isEditing: boolean;
  canEdit: boolean;
  currentValue: string;
  errorMessage?: string;
  conflictingKeys: Set<string>;
  crossModConflicts?: Map<string, string[]>;
  onFieldChange: (fieldId: string, value: string) => void;
  onOpenAdvancedKeybind: (fieldId: string) => void;
}

export function IniFieldRow({
  field,
  isEditing,
  canEdit,
  currentValue,
  errorMessage,
  conflictingKeys,
  crossModConflicts,
  onFieldChange,
  onOpenAdvancedKeybind,
}: IniFieldRowProps) {
  const { t } = useTranslation(['preview']);
  const isPrimary = field.label === 'key';
  const hasLocalConflict = conflictingKeys.has(canonicalizeKeyBinding(currentValue));
  const crossConflictOwners =
    crossModConflicts?.get(normalizeKeySignature(currentValue) ?? '') ?? [];

  const conflictMessage = hasLocalConflict
    ? crossConflictOwners.length > 0
      ? `${t('preview:ini_editor.conflict_tooltip')} · ${t(
          'preview:ini_editor.cross_mod_conflict_tooltip',
          { owners: crossConflictOwners.join(', ') },
        )}`
      : t('preview:ini_editor.conflict_tooltip')
    : crossConflictOwners.length > 0
      ? t('preview:ini_editor.cross_mod_conflict_tooltip', {
          owners: crossConflictOwners.join(', '),
        })
      : null;

  if (isEditing) {
    return (
      <div
        className={`flex w-full items-center gap-3 rounded-md border px-3 py-1.5 transition-[background-color,border-color] duration-150 ${
          isPrimary
            ? 'bg-primary/5 border-primary/30 shadow-sm'
            : 'bg-base-200/30 border-base-content/10'
        } ${errorMessage ? 'border-error!' : ''}`}
        title={errorMessage}
      >
        <span
          className={`text-xs font-mono w-12 text-left select-none ${
            isPrimary ? 'text-primary font-bold' : 'text-base-content/60'
          }`}
        >
          {field.label}
        </span>
        <div className="flex-1 flex items-center gap-1 group/input">
          <input
            type="text"
            className={`input input-xs w-full h-7 px-3 font-mono ${
              isPrimary
                ? 'input-primary bg-base-100/90 font-bold shadow-inner text-base-content'
                : 'input-bordered bg-base-100/50'
            } ${errorMessage ? 'input-error bg-error/10' : ''}`}
            value={currentValue}
            onChange={(e) => onFieldChange(field.id, e.target.value)}
            disabled={!canEdit}
            placeholder={t('preview:ini_editor.enter_field', { label: field.label })}
          />
          {conflictMessage && (
            <div className="tooltip tooltip-left" data-tip={conflictMessage}>
              <TriangleAlert size={13} className="ml-1 text-base-content/45" />
            </div>
          )}
          <button
            type="button"
            className={`btn btn-xs btn-square ${
              isPrimary
                ? 'btn-ghost text-primary hover:bg-primary/20'
                : 'btn-ghost text-base-content/50 hover:text-primary hover:bg-primary/10'
            }`}
            title={t('preview:ini_editor.auto_detect')}
            onClick={() => onOpenAdvancedKeybind(field.id)}
            disabled={!canEdit}
          >
            <Keyboard size={14} />
          </button>
        </div>
      </div>
    );
  }

  const displayInfo = formatKeybindDisplay(currentValue);

  return (
    <div
      className={`group/ro flex w-full items-center gap-3 rounded-md border px-3 py-1.5 transition-[background-color,border-color] duration-150 ${
        isPrimary ? 'bg-primary/5 border-primary/15' : 'border-transparent bg-transparent'
      }`}
    >
      <span
        className={`text-xs font-mono w-12 text-left select-none ${
          isPrimary ? 'text-primary font-bold' : 'text-base-content/50'
        }`}
      >
        {field.label}
      </span>
      <div className="flex-1 min-w-0 flex items-center gap-2">
        {canEdit ? (
          <button
            type="button"
            className="inline-flex items-center gap-1.5 rounded text-left hover:opacity-85 focus-visible:outline focus-visible:outline-2 focus-visible:outline-primary"
            title={t('preview:ini_editor.auto_detect')}
            onClick={() => onOpenAdvancedKeybind(field.id)}
          >
            <kbd
              title={displayInfo.raw}
              className="kbd kbd-sm h-auto min-h-6 cursor-pointer whitespace-nowrap border-base-content/15 bg-base-100 px-2.5 py-0.5 text-left leading-tight text-base-content shadow-none"
            >
              {displayInfo.display}
            </kbd>
            <Keyboard
              size={12}
              aria-hidden="true"
              className="shrink-0 text-base-content/45 opacity-0 transition-opacity group-hover/ro:opacity-100 group-focus-within/ro:opacity-100"
            />
          </button>
        ) : (
          <kbd
            title={displayInfo.raw}
            className="kbd kbd-sm h-auto min-h-6 whitespace-nowrap border-base-content/15 bg-base-100 px-2.5 py-0.5 text-left leading-tight text-base-content shadow-none"
          >
            {displayInfo.display}
          </kbd>
        )}
        {conflictMessage && (
          <div className="tooltip tooltip-left" data-tip={conflictMessage}>
            <TriangleAlert size={13} className="shrink-0 text-base-content/45" />
          </div>
        )}
      </div>
    </div>
  );
}
