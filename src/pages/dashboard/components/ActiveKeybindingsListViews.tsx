import { Fragment, type RefObject } from 'react';
import { useTranslation } from 'react-i18next';
import type { ActiveKeyBinding } from '@/entities/settings';
import type { SharedKeyInfo } from '@/shared/lib/keybindingDisplay';
import VirtualList from '@/shared/ui/components/ui/VirtualList';
import {
  ActiveKeybindingDesktopRow,
  ActiveKeybindingMobileCard,
  ActiveKeybindingTableRow,
  KeybindingGroupHeader,
} from './ActiveKeybindingsRows';
import {
  getEditingField,
  KEYBINDING_DESKTOP_GRID,
  keybindingKey,
  type EditableFieldName,
  type KeybindingGroup,
  type KeybindingListItem,
} from './activeKeybindingsModel';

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
  sharedKeys: ReadonlyMap<string, SharedKeyInfo>;
  showSharedCount: boolean;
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
  sharedKeys,
  showSharedCount,
  onToggleGroup,
  onEditField,
  onCancelEdit,
}: ActiveKeybindingsListViewsProps) {
  const { t } = useTranslation(['dashboard']);

  const renderGroupHeader = (group: KeybindingGroup, variant: 'desktop' | 'mobile' | 'table') => (
    <KeybindingGroupHeader
      gameId={gameId}
      group={group}
      collapsed={collapsedGroups.has(group.folderPath)}
      onToggle={() => onToggleGroup(group.folderPath)}
      variant={variant}
    />
  );

  const rowPropsFor = (keybinding: ActiveKeyBinding) => ({
    gameId,
    keybinding,
    canEdit,
    sharedKeys,
    showSharedCount,
    onEditField: (field: EditableFieldName) => onEditField(keybinding, field),
    editingField: getEditingField(editingTarget, gameId, keybinding),
    onCancelEdit,
  });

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
                renderGroupHeader(item.group, 'mobile')
              ) : (
                <ActiveKeybindingMobileCard {...rowPropsFor(item.keybinding)} />
              )
            }
          />
        ) : (
          groups.map((group) => (
            <section key={group.folderPath} className="space-y-2">
              {renderGroupHeader(group, 'mobile')}
              {!collapsedGroups.has(group.folderPath) &&
                group.keybindings.map((keybinding) => (
                  <ActiveKeybindingMobileCard
                    key={keybindingKey(keybinding)}
                    {...rowPropsFor(keybinding)}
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
              className={`${KEYBINDING_DESKTOP_GRID} sticky z-30 shrink-0 rounded-t-lg border-b border-base-300 bg-base-200 py-2 text-xs font-medium text-base-content/65`}
              style={{
                paddingRight: `calc(0.75rem + ${scrollbarWidth}px)`,
                top: `calc(var(--workspace-topbar-height) + ${stickyToolbarHeight}px - 1px)`,
              }}
            >
              <span className="pl-6">{t('keys.table_section')}</span>
              <span>{t('keys.table_key')}</span>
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
                    {renderGroupHeader(group, 'desktop')}
                  </div>
                );
              }}
              renderItem={(item) =>
                item.type === 'group' ? (
                  renderGroupHeader(item.group, 'desktop')
                ) : (
                  <ActiveKeybindingDesktopRow {...rowPropsFor(item.keybinding)} />
                )
              }
            />
          </div>
        ) : (
          <div className="hidden max-h-[min(90vh,60rem)] overflow-auto sm:block">
            <table className="table table-xs table-zebra">
              <thead className="sticky top-0 z-20 bg-base-200">
                <tr>
                  <th className="pl-8">{t('keys.table_section')}</th>
                  <th>{t('keys.table_key')}</th>
                </tr>
              </thead>
              <tbody>
                {groups.map((group) => (
                  <Fragment key={group.folderPath}>
                    <tr>
                      <th colSpan={2} className="sticky top-6 z-10 bg-base-200/95 p-0">
                        {renderGroupHeader(group, 'table')}
                      </th>
                    </tr>
                    {!collapsedGroups.has(group.folderPath) &&
                      group.keybindings.map((keybinding) => (
                        <ActiveKeybindingTableRow
                          key={keybindingKey(keybinding)}
                          {...rowPropsFor(keybinding)}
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
