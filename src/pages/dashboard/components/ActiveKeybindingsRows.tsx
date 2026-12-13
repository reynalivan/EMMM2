import { ChevronDown, ChevronRight, Pencil } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { ActiveKeyBinding } from '@/entities/settings';
import { ModThumbnail } from '@/entities/mod';
import { DashboardKeybindingInlineEditor } from './DashboardKeybindingEditDialog';
import type { EditableFieldName, KeybindingGroup } from './activeKeybindingsModel';

const KEYBINDING_DESKTOP_GRID =
  'grid grid-cols-[minmax(8rem,1.05fr)_minmax(9rem,1.15fr)_minmax(5.5rem,.85fr)_minmax(9rem,1.35fr)_minmax(8rem,1.15fr)] items-center gap-1.5 pl-3';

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
      <span className="badge badge-ghost badge-sm shrink-0">
        {t('keys.group_count', { count: group.keybindings.length })}
      </span>
    </button>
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
}) {
  const { t } = useTranslation(['dashboard']);
  const fieldLabel = t(field === 'key' ? 'keys.table_key' : 'keys.table_back');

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

  if (!canEdit) {
    return <kbd className="kbd kbd-xs whitespace-nowrap">{value}</kbd>;
  }

  return (
    <button
      type="button"
      className="group/key inline-flex max-w-full min-w-0 items-center gap-1 rounded-sm p-0.5 text-left hover:bg-base-300/70 focus-visible:outline focus-visible:outline-2 focus-visible:outline-primary"
      aria-label={t('keys.edit_field', { field: fieldLabel, mod: modName })}
      title={t('keys.edit_field', { field: fieldLabel, mod: modName })}
      onClick={onEdit}
    >
      <kbd className="kbd kbd-xs max-w-full truncate whitespace-nowrap">{value}</kbd>
      <Pencil
        size={10}
        aria-hidden="true"
        className="shrink-0 text-base-content/55 opacity-0 transition-opacity group-hover/key:opacity-100 group-focus-visible/key:opacity-100"
      />
    </button>
  );
}

export function ActiveKeybindingTableRow({
  gameId,
  keybinding,
  canEdit,
  onEditField,
  editingField,
  onCancelEdit,
}: {
  gameId: string;
  keybinding: ActiveKeyBinding;
  canEdit: boolean;
  onEditField: (field: EditableFieldName) => void;
  editingField: EditableFieldName | null;
  onCancelEdit: () => void;
}) {
  return (
    <tr>
      <td className="max-w-48 pl-8">
        <KeybindingCatalogMetadata keybinding={keybinding} />
      </td>
      <td>
        <KeybindingControlSummary keybinding={keybinding} />
      </td>
      <td className="max-w-40 truncate text-base-content/60">{keybinding.section_name}</td>
      <td>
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
        />
      </td>
      <td>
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
        />
      </td>
    </tr>
  );
}

function KeybindingControlSummary({ keybinding }: { keybinding: ActiveKeyBinding }) {
  const { t } = useTranslation(['dashboard']);

  return (
    <div className="flex min-w-0 items-center gap-2">
      <span className="badge badge-ghost badge-xs shrink-0">
        {t(`keys.control_kind.${keybinding.control_kind}`)}
      </span>
      <span
        className="min-w-0 truncate text-base-content/60"
        title={keybinding.value_summary ?? undefined}
      >
        {keybinding.value_summary ?? '-'}
      </span>
    </div>
  );
}

export function ActiveKeybindingDesktopRow({
  gameId,
  keybinding,
  canEdit,
  onEditField,
  editingField,
  onCancelEdit,
}: {
  gameId: string;
  keybinding: ActiveKeyBinding;
  canEdit: boolean;
  onEditField: (field: EditableFieldName) => void;
  editingField: EditableFieldName | null;
  onCancelEdit: () => void;
}) {
  return (
    <article
      className={`${KEYBINDING_DESKTOP_GRID} min-h-10 border-b border-base-300 py-1 pr-3 text-xs last:border-b-0`}
    >
      <div className="min-w-0 pl-6">
        <KeybindingCatalogMetadata keybinding={keybinding} />
      </div>
      <KeybindingControlSummary keybinding={keybinding} />
      <span className="truncate text-base-content/60">{keybinding.section_name}</span>
      <span className="min-w-0">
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
        />
      </span>
      <span className="min-w-0">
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
        />
      </span>
    </article>
  );
}

export function ActiveKeybindingMobileCard({
  gameId,
  keybinding,
  canEdit,
  onEditField,
  editingField,
  onCancelEdit,
}: {
  gameId: string;
  keybinding: ActiveKeyBinding;
  canEdit: boolean;
  onEditField: (field: EditableFieldName) => void;
  editingField: EditableFieldName | null;
  onCancelEdit: () => void;
}) {
  const { t } = useTranslation(['dashboard']);

  return (
    <article className="rounded-lg border border-base-300 bg-base-100/40 p-3">
      <div className="min-w-0">
        <KeybindingCatalogMetadata keybinding={keybinding} />
        <p className="truncate text-xs text-base-content/60">{keybinding.section_name}</p>
      </div>
      <dl className="mt-3 grid grid-cols-2 gap-x-4 gap-y-2 text-xs">
        <div>
          <dt className="text-base-content/50">{t('keys.table_key')}</dt>
          <dd className="mt-0.5">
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
            />
          </dd>
        </div>
        <div>
          <dt className="text-base-content/50">{t('keys.table_back')}</dt>
          <dd className="mt-0.5">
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
            />
          </dd>
        </div>
        <div>
          <dt className="text-base-content/50">{t('keys.table_control')}</dt>
          <dd className="mt-0.5">
            <span className="badge badge-ghost badge-xs">
              {t(`keys.control_kind.${keybinding.control_kind}`)}
            </span>
          </dd>
        </div>
        <div className="min-w-0">
          <dt className="text-base-content/50">{t('keys.table_values')}</dt>
          <dd
            className="mt-0.5 truncate text-base-content/70"
            title={keybinding.value_summary ?? undefined}
          >
            {keybinding.value_summary ?? '-'}
          </dd>
        </div>
      </dl>
    </article>
  );
}

function KeybindingCatalogMetadata({ keybinding }: { keybinding: ActiveKeyBinding }) {
  const { t } = useTranslation(['dashboard']);
  const hasClassification = Boolean(keybinding.object_type);
  const hasAlias = Boolean(keybinding.matched_alias_name);

  if (!hasClassification && !hasAlias) {
    return null;
  }

  return (
    <div className="flex min-w-0 items-center gap-1 text-[10px] text-base-content/55">
      {hasClassification && (
        <span className="badge badge-ghost badge-xs">{keybinding.object_type}</span>
      )}
      {hasAlias && (
        <span className="truncate" title={keybinding.matched_alias_name ?? undefined}>
          {t('keys.alias', { alias: keybinding.matched_alias_name })}
        </span>
      )}
    </div>
  );
}
