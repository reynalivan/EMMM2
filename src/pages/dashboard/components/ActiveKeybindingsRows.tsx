import { useMemo, useState } from 'react';
import { ChevronDown, ChevronRight, Pencil, Play } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { ActiveKeyBinding } from '@/entities/settings';
import {
  formatCompactValueSummary,
  formatControlSectionLabel,
  getFieldShareSummary,
  type SharedKeyInfo,
} from '@/shared/lib/keybindingDisplay';
import { formatBackHintText, formatKeyDisplay } from '@/shared/lib/formatKeyToken';
import { triggerModKeybindWithFeedback } from '@/shared/lib/triggerModKeybind';
import { ModThumbnail } from '@/entities/mod';
import {
  SharedKeyIndicator,
  type SharedKeyLabels,
} from '@/shared/ui/components/ui/SharedKeyIndicator';
import { DashboardKeybindingInlineEditor } from './DashboardKeybindingEditDialog';
import {
  KEYBINDING_DESKTOP_GRID,
  type EditableFieldName,
  type KeybindingGroup,
} from './activeKeybindingsModel';

export function KeybindingGroupHeader({
  gameId,
  group,
  collapsed,
  onToggle,
  variant,
}: {
  gameId: string;
  group: KeybindingGroup;
  collapsed: boolean;
  onToggle: () => void;
  variant: 'desktop' | 'mobile' | 'table';
}) {
  const { t } = useTranslation(['dashboard']);
  const Chevron = collapsed ? ChevronRight : ChevronDown;
  const thumbnailSize = variant === 'mobile' ? 'size-9' : 'size-7';

  const showObjectType =
    Boolean(group.objectType?.trim()) && group.objectType?.trim().toLowerCase() !== 'other';

  return (
    <button
      type="button"
      className="flex w-full min-w-0 items-center gap-2 rounded-md px-2 py-2 text-left hover:bg-base-300/60 focus-visible:outline focus-visible:outline-2 focus-visible:outline-primary"
      aria-expanded={!collapsed}
      aria-label={t(collapsed ? 'keys.expand_group' : 'keys.collapse_group', {
        mod: group.modName,
      })}
      onClick={onToggle}
    >
      <Chevron size={15} aria-hidden="true" className="shrink-0 text-base-content/55" />
      <ModThumbnail gameId={gameId} folderPath={group.folderPath} sizeClassName={thumbnailSize} />
      <span className="min-w-0 truncate text-sm font-medium" title={group.modName}>
        {group.modName}
      </span>
      {showObjectType && (
        <span className="badge badge-ghost badge-xs shrink-0 text-base-content/65">
          {group.objectType}
        </span>
      )}
      {group.alias && (
        <span className="badge badge-outline badge-xs shrink-0 text-base-content/65">
          {group.alias}
        </span>
      )}
      <span className="badge badge-ghost badge-sm shrink-0">
        {t('keys.group_count', { count: group.keybindings.length })}
      </span>
    </button>
  );
}

function useDashboardSharedKeyLabels(): SharedKeyLabels {
  const { t } = useTranslation(['dashboard']);
  return useMemo(
    () => ({
      ariaShared: (count) => t('keys.conflict_badge', { count }),
      ariaSameTarget: (count) => t('keys.shared_same_target', { count }),
      hintActive: t('keys.shared_hint_active'),
      hintSameTarget: t('keys.shared_hint_same_target'),
      moreCount: (count) => t('keys.shared_more', { count }),
    }),
    [t],
  );
}

function KeybindingValueButton({
  value,
  field,
  modName,
  canEdit,
  onEdit,
  gameId,
  keybinding,
  editingField,
  onCancelEdit,
  sharedKeys,
  showSharedCount,
}: {
  value: string | null;
  field: EditableFieldName;
  modName: string;
  canEdit: boolean;
  onEdit: () => void;
  gameId: string;
  keybinding: ActiveKeyBinding;
  editingField: EditableFieldName | null;
  onCancelEdit: () => void;
  sharedKeys?: ReadonlyMap<string, SharedKeyInfo>;
  showSharedCount?: boolean;
}) {
  const { t } = useTranslation(['dashboard']);
  const sharedLabels = useDashboardSharedKeyLabels();
  const [isTriggering, setIsTriggering] = useState(false);
  const fieldLabel = t(field === 'key' ? 'keys.table_key' : 'keys.table_back');
  const shareSummary = sharedKeys ? getFieldShareSummary(keybinding, value, sharedKeys) : null;

  const handleTrigger = async () => {
    const trimmed = value?.trim();
    if (!trimmed || !gameId || isTriggering) return;
    setIsTriggering(true);
    try {
      await triggerModKeybindWithFeedback(gameId, trimmed, {
        sent: t('keys.trigger_sent', { binding: trimmed }),
        focusRequired: t('keys.trigger_focus_required', { binding: trimmed }),
        failed: t('keys.trigger_failed', { error: '{{error}}' }),
      });
    } finally {
      setIsTriggering(false);
    }
  };

  if (editingField === field) {
    return (
      <DashboardKeybindingInlineEditor
        gameId={gameId}
        keybinding={keybinding}
        field={field}
        onClose={onCancelEdit}
      />
    );
  }

  if (!value) {
    return <span className="text-base-content/40">-</span>;
  }

  const triggerButton = gameId ? (
    <button
      type="button"
      className={`btn btn-ghost btn-xs btn-square h-5 min-h-5 w-5 shrink-0 transition-opacity ${
        isTriggering
          ? 'opacity-100'
          : 'sm:opacity-0 sm:group-hover/row:opacity-100 sm:group-focus-within/row:opacity-100 focus-visible:opacity-100'
      }`}
      disabled={isTriggering}
      onClick={() => void handleTrigger()}
      aria-label={t('keys.trigger_binding', { binding: value.trim() })}
      title={t('keys.trigger_binding', { binding: value.trim() })}
    >
      <Play size={10} aria-hidden="true" />
    </button>
  ) : null;

  const displayValue =
    field === 'back' && keybinding.key?.trim()
      ? formatBackHintText(keybinding.key, value) || formatKeyDisplay(value) || value
      : formatKeyDisplay(value) || value;

  const isInlineBackHint = field === 'back' && Boolean(keybinding.key?.trim());

  const sharedIndicator = shareSummary ? (
    <SharedKeyIndicator summary={shareSummary} labels={sharedLabels} showCount={showSharedCount} />
  ) : null;

  const token = isInlineBackHint ? (
    <span
      className={`${canEdit ? 'max-w-full ' : ''}truncate font-mono text-[11px] text-base-content/60 whitespace-nowrap`}
      title={value}
    >
      {displayValue}
    </span>
  ) : (
    <kbd
      className={`kbd kbd-xs ${canEdit ? 'max-w-full truncate ' : ''}whitespace-nowrap`}
      title={value}
    >
      {displayValue}
    </kbd>
  );

  return (
    <span className="inline-flex max-w-full min-w-0 items-center gap-1">
      {canEdit ? (
        <button
          type="button"
          className="group/key inline-flex max-w-full min-w-0 items-center gap-1 rounded-sm p-0.5 text-left hover:bg-base-300/70 focus-visible:outline focus-visible:outline-2 focus-visible:outline-primary"
          aria-label={t('keys.edit_field', { field: fieldLabel, mod: modName })}
          title={t('keys.edit_field', { field: fieldLabel, mod: modName })}
          onClick={onEdit}
        >
          {token}
          <Pencil
            size={10}
            aria-hidden="true"
            className="shrink-0 text-base-content/55 opacity-0 transition-opacity group-hover/row:opacity-100 group-focus-within/row:opacity-100"
          />
        </button>
      ) : (
        token
      )}
      {sharedIndicator}
      {triggerButton}
    </span>
  );
}

function KeybindingPairCell({
  gameId,
  keybinding,
  canEdit,
  sharedKeys,
  showSharedCount,
  onEditField,
  editingField,
  onCancelEdit,
}: {
  gameId: string;
  keybinding: ActiveKeyBinding;
  canEdit: boolean;
  sharedKeys?: ReadonlyMap<string, SharedKeyInfo>;
  showSharedCount?: boolean;
  onEditField: (field: EditableFieldName) => void;
  editingField: EditableFieldName | null;
  onCancelEdit: () => void;
}) {
  const hasKey = Boolean(keybinding.key?.trim()) || editingField === 'key';
  const hasBack = Boolean(keybinding.back?.trim()) || editingField === 'back';

  if (!hasKey && !hasBack) {
    return <span className="text-base-content/40">-</span>;
  }

  return (
    <div className="flex min-w-0 flex-wrap items-center gap-1.5">
      {hasKey && (
        <KeybindingValueButton
          value={keybinding.key}
          field="key"
          modName={keybinding.mod_name}
          canEdit={canEdit}
          onEdit={() => onEditField('key')}
          gameId={gameId}
          keybinding={keybinding}
          editingField={editingField}
          onCancelEdit={onCancelEdit}
          sharedKeys={sharedKeys}
          showSharedCount={showSharedCount}
        />
      )}
      {hasKey && hasBack && (
        <span aria-hidden="true" className="text-xs text-base-content/35">
          /
        </span>
      )}
      {hasBack && (
        <KeybindingValueButton
          value={keybinding.back}
          field="back"
          modName={keybinding.mod_name}
          canEdit={canEdit}
          onEdit={() => onEditField('back')}
          gameId={gameId}
          keybinding={keybinding}
          editingField={editingField}
          onCancelEdit={onCancelEdit}
          sharedKeys={sharedKeys}
          showSharedCount={showSharedCount}
        />
      )}
    </div>
  );
}

function isMeaningfulSummary(text: string): boolean {
  const trimmed = text.trim();
  if (!trimmed || trimmed === '-') return false;
  // Hide pure binary toggle boilerplate like "0 / 1" or "0, 1"
  return !/^[01]\s*([/,]\s*[01])+$/.test(trimmed);
}

function KeybindingSectionLabel({ keybinding }: { keybinding: ActiveKeyBinding }) {
  const displayLabel =
    keybinding.control_label?.trim() || formatControlSectionLabel(keybinding.section_name);
  const summary = formatCompactValueSummary(keybinding.value_summary);
  const showInlineSummary = isMeaningfulSummary(summary.text);

  return (
    <div className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-0.5">
      <span className="truncate font-medium text-base-content/90" title={keybinding.section_name}>
        {displayLabel}
      </span>
      {showInlineSummary && (
        <span
          className="max-w-44 truncate text-[11px] text-base-content/50 tabular-nums"
          title={summary.title}
        >
          {summary.text}
        </span>
      )}
    </div>
  );
}

interface ActiveKeybindingRowProps {
  gameId: string;
  keybinding: ActiveKeyBinding;
  canEdit: boolean;
  sharedKeys?: ReadonlyMap<string, SharedKeyInfo>;
  showSharedCount?: boolean;
  onEditField: (field: EditableFieldName) => void;
  editingField: EditableFieldName | null;
  onCancelEdit: () => void;
}

export function ActiveKeybindingTableRow(props: ActiveKeybindingRowProps) {
  return (
    <tr className="group/row">
      <td className="max-w-72 pl-8">
        <KeybindingSectionLabel keybinding={props.keybinding} />
      </td>
      <td>
        <KeybindingPairCell {...props} showSharedCount={props.showSharedCount ?? false} />
      </td>
    </tr>
  );
}

export function ActiveKeybindingDesktopRow(props: ActiveKeybindingRowProps) {
  return (
    <article
      className={`group/row ${KEYBINDING_DESKTOP_GRID} min-h-9 border-b border-base-300 py-1 pr-3 text-xs last:border-b-0 hover:bg-base-300/25`}
    >
      <div className="min-w-0 pl-6">
        <KeybindingSectionLabel keybinding={props.keybinding} />
      </div>
      <div className="min-w-0">
        <KeybindingPairCell {...props} showSharedCount={props.showSharedCount ?? false} />
      </div>
    </article>
  );
}

export function ActiveKeybindingMobileCard(props: ActiveKeybindingRowProps) {
  return (
    <article className="group/row rounded-lg border border-base-300 bg-base-100/40 p-3">
      <div className="text-xs font-medium">
        <KeybindingSectionLabel keybinding={props.keybinding} />
      </div>
      <div className="mt-2">
        <KeybindingPairCell {...props} showSharedCount={props.showSharedCount ?? false} />
      </div>
    </article>
  );
}
