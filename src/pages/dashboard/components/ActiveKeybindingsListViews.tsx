import { Fragment, type RefObject } from 'react';
import { useTranslation } from 'react-i18next';
import type { ActiveKeyBinding } from '@/entities/settings';
import VirtualList from '@/shared/ui/components/ui/VirtualList';
import {
  ActiveKeybindingDesktopRow,
  ActiveKeybindingMobileCard,
  ActiveKeybindingTableRow,
  KeybindingGroupHeader,
} from './ActiveKeybindingsRows';
import {
  getEditingField,
  keybindingKey,
  type EditableFieldName,
  type KeybindingGroup,
  type KeybindingListItem,
} from './activeKeybindingsModel';

const KEYBINDING_DESKTOP_GRID =
  'grid grid-cols-[minmax(8rem,1.05fr)_minmax(9rem,1.15fr)_minmax(5.5rem,.85fr)_minmax(9rem,1.35fr)_minmax(8rem,1.15fr)] items-center gap-1.5 pl-3';

function keybindingListItemKey(item: KeybindingListItem): string {
  return item.type === 'group'
    ? `group:${item.group.folderPath}`
    : `binding:${keybindingKey(item.keybinding)}`;
}

interface ActiveKeybindingsListViewsProps {
  gameId: string;
  canEdit: boolean;
  shouldVirtualize: boolean;
  groups: KeybindingGroup[];
  visibleListItems: KeybindingListItem[];
  collapsedGroups: ReadonlySet<string>;
  editingTarget: {
    gameId: string;
    keybinding: ActiveKeyBinding;
    field: EditableFieldName;
  } | null;
  virtualizedListFrameRef: RefObject<HTMLDivElement | null>;
  virtualizedTableHeaderRef: RefObject<HTMLDivElement | null>;
  scrollbarWidth: number;
  stickyToolbarHeight: number;
  stickyGroupOffset: number;
  onToggleGroup: (folderPath: string) => void;
  onEditField: (keybinding: ActiveKeyBinding, field: EditableFieldName) => void;
  onCancelEdit: () => void;
}

export function ActiveKeybindingsListViews({
  gameId,
  canEdit,
  shouldVirtualize,
  groups,
  visibleListItems,
  collapsedGroups,
  editingTarget,
  virtualizedListFrameRef,
  virtualizedTableHeaderRef,
  scrollbarWidth,
  stickyToolbarHeight,
  stickyGroupOffset,
  onToggleGroup,
  onEditField,
  onCancelEdit,
}: ActiveKeybindingsListViewsProps) {
  const { t } = useTranslation(['dashboard']);

  return (
    <>
      <div className="space-y-2 sm:hidden" data-testid="active-keybindings-mobile-cards">
        {shouldVirtualize ? (
          <VirtualList
            ariaLabel={t('keys.title')}
            className="h-[min(55vh,34rem)]"
            contentClassName="pr-1"
            estimateSize={(item) => (item.type === 'group' ? 48 : 176)}
            getItemKey={keybindingListItemKey}
            items={visibleListItems}
            renderItem={(item) =>
              item.type === 'group' ? (
                <KeybindingGroupHeader
                  gameId={gameId}
                  group={item.group}
                  collapsed={collapsedGroups.has(item.group.folderPath)}
                  onToggle={() => onToggleGroup(item.group.folderPath)}
                  variant="mobile"
                />
              ) : (
                <ActiveKeybindingMobileCard
                  gameId={gameId}
                  keybinding={item.keybinding}
                  canEdit={canEdit}
                  onEditField={(field) => onEditField(item.keybinding, field)}
                  editingField={getEditingField(editingTarget, gameId, item.keybinding)}
                  onCancelEdit={onCancelEdit}
                />
              )
            }
          />
        ) : (
          groups.map((group) => (
            <section key={group.folderPath} className="space-y-2">
              <KeybindingGroupHeader
                gameId={gameId}
                group={group}
                collapsed={collapsedGroups.has(group.folderPath)}
                onToggle={() => onToggleGroup(group.folderPath)}
                variant="mobile"
              />
              {!collapsedGroups.has(group.folderPath) &&
                group.keybindings.map((keybinding) => (
                  <ActiveKeybindingMobileCard
                    gameId={gameId}
                    key={keybindingKey(keybinding)}
                    keybinding={keybinding}
                    canEdit={canEdit}
                    onEditField={(field) => onEditField(keybinding, field)}
                    editingField={getEditingField(editingTarget, gameId, keybinding)}
                    onCancelEdit={onCancelEdit}
                  />
                ))}
            </section>
          ))
        )}
      </div>
      <div className="-mt-2.5 hidden sm:block">
        {shouldVirtualize ? (
          <div
            ref={virtualizedListFrameRef}
            className="flex h-[min(90vh,60rem)] flex-col rounded-lg border border-base-300"
          >
            <div
              ref={virtualizedTableHeaderRef}
              className={`${KEYBINDING_DESKTOP_GRID} sticky z-50 shrink-0 rounded-t-lg border-b border-base-300 bg-base-200 py-2 text-xs font-medium text-base-content/65`}
              style={{
                paddingRight: `calc(0.75rem + ${scrollbarWidth}px)`,
                top: `calc(var(--workspace-topbar-height) + ${stickyToolbarHeight}px - 1px)`,
              }}
            >
              <span>{t('keys.table_mod')}</span>
              <span>{t('keys.table_behavior')}</span>
              <span>{t('keys.table_section')}</span>
              <span>{t('keys.table_key')}</span>
              <span>{t('keys.table_back')}</span>
            </div>
            <VirtualList
              ariaLabel={t('keys.title')}
              className="min-h-0 flex-1 rounded-b-lg"
              estimateSize={(item) =>
                item.type === 'group'
                  ? 48
                  : getEditingField(editingTarget, gameId, item.keybinding)
                    ? 56
                    : 40
              }
              getItemKey={keybindingListItemKey}
              items={visibleListItems}
              stickyItemOffset={stickyGroupOffset}
              stickyItemContent={(item) => {
                if (item.type === 'group' && stickyGroupOffset <= 0) return null;
                const group =
                  item.type === 'group'
                    ? item.group
                    : groups.find((entry) => entry.folderPath === item.keybinding.folder_path);
                if (!group) return null;

                return (
                  <div className="border-b border-base-300 bg-base-200 shadow-sm">
                    <KeybindingGroupHeader
                      gameId={gameId}
                      group={group}
                      collapsed={collapsedGroups.has(group.folderPath)}
                      onToggle={() => onToggleGroup(group.folderPath)}
                      variant="desktop"
                    />
                  </div>
                );
              }}
              renderItem={(item) =>
                item.type === 'group' ? (
                  <KeybindingGroupHeader
                    gameId={gameId}
                    group={item.group}
                    collapsed={collapsedGroups.has(item.group.folderPath)}
                    onToggle={() => onToggleGroup(item.group.folderPath)}
                    variant="desktop"
                  />
                ) : (
                  <ActiveKeybindingDesktopRow
                    gameId={gameId}
                    keybinding={item.keybinding}
                    canEdit={canEdit}
                    onEditField={(field) => onEditField(item.keybinding, field)}
                    editingField={getEditingField(editingTarget, gameId, item.keybinding)}
                    onCancelEdit={onCancelEdit}
                  />
                )
              }
            />
          </div>
        ) : (
          <div className="hidden max-h-[min(90vh,60rem)] overflow-auto sm:block">
            <table className="table table-xs table-zebra">
              <thead className="sticky top-0 z-20 bg-base-200">
                <tr>
                  <th>{t('keys.table_mod')}</th>
                  <th>{t('keys.table_behavior')}</th>
                  <th>{t('keys.table_section')}</th>
                  <th>{t('keys.table_key')}</th>
                  <th>{t('keys.table_back')}</th>
                </tr>
              </thead>
              <tbody>
                {groups.map((group) => (
                  <Fragment key={group.folderPath}>
                    <tr>
                      <th colSpan={5} className="sticky top-6 z-10 bg-base-200/95 p-0">
                        <KeybindingGroupHeader
                          gameId={gameId}
                          group={group}
                          collapsed={collapsedGroups.has(group.folderPath)}
                          onToggle={() => onToggleGroup(group.folderPath)}
                          variant="table"
                        />
                      </th>
                    </tr>
                    {!collapsedGroups.has(group.folderPath) &&
                      group.keybindings.map((keybinding) => (
                        <ActiveKeybindingTableRow
                          gameId={gameId}
                          key={keybindingKey(keybinding)}
                          keybinding={keybinding}
                          canEdit={canEdit}
                          onEditField={(field) => onEditField(keybinding, field)}
                          editingField={getEditingField(editingTarget, gameId, keybinding)}
                          onCancelEdit={onCancelEdit}
                        />
                      ))}
                  </Fragment>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </div>
    </>
  );
}
