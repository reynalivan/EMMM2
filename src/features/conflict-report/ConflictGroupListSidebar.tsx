import { MoreHorizontal, Search, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { ConflictModSet } from './conflictResolution';

interface ConflictGroupListSidebarProps {
  filter: 'unresolved' | 'resolved' | 'ignored';
  groupSearch: string;
  onGroupSearchChange: (value: string) => void;
  displayedConflictSets: ConflictModSet[];
  visibleConflictSets: ConflictModSet[];
  selectedConflictSets: ConflictModSet[];
  unresolvedConflictSets: ConflictModSet[];
  activeConflictSet: ConflictModSet | undefined;
  selectedGroupKeys: ReadonlySet<string>;
  allDisplayedSelected: boolean;
  isBusy: boolean;
  isInteractionDisabled: boolean;
  getGroupName: (group: ConflictModSet) => string;
  onSelectGroups: (groups: ConflictModSet[], selected: boolean) => void;
  onClearSelection: () => void;
  onIgnoreGroups: (groups: ConflictModSet[], ignored: boolean) => Promise<void>;
  onSelectActiveKey: (key: string) => void;
}

export default function ConflictGroupListSidebar({
  filter,
  groupSearch,
  onGroupSearchChange,
  displayedConflictSets,
  visibleConflictSets,
  selectedConflictSets,
  unresolvedConflictSets,
  activeConflictSet,
  selectedGroupKeys,
  allDisplayedSelected,
  isBusy,
  isInteractionDisabled,
  getGroupName,
  onSelectGroups,
  onClearSelection,
  onIgnoreGroups,
  onSelectActiveKey,
}: ConflictGroupListSidebarProps) {
  const { t } = useTranslation(['scanner']);

  return (
    <aside className="flex min-h-0 flex-col border-b border-base-content/10 lg:border-b-0 lg:border-r lg:pr-4">
      <label className="relative mt-3 block shrink-0">
        <Search
          size={16}
          className="pointer-events-none absolute left-3 top-1/2 z-10 -translate-y-1/2 text-base-content/55"
          aria-hidden="true"
        />
        <input
          type="search"
          value={groupSearch}
          onChange={(event) => onGroupSearchChange(event.target.value)}
          placeholder={t('scanner:conflict_modal.search_groups')}
          aria-label={t('scanner:conflict_modal.search_groups')}
          className="input input-sm min-h-10 w-full border-base-content/10 bg-base-200/40 pl-9 text-sm"
        />
      </label>

      {filter !== 'resolved' && (
        <div className="flex min-h-12 shrink-0 items-center gap-2 border-b border-base-content/10 py-2">
          <label className="flex min-w-0 flex-1 cursor-pointer items-center gap-2 text-xs text-base-content/70">
            <input
              type="checkbox"
              className="checkbox checkbox-warning checkbox-xs"
              checked={allDisplayedSelected}
              onChange={(event) => onSelectGroups(visibleConflictSets, event.target.checked)}
              disabled={isInteractionDisabled}
              aria-label={t('scanner:conflict_modal.select_all')}
            />
            <span className="truncate">{t('scanner:conflict_modal.select_all_short')}</span>
          </label>
          <span
            className="shrink-0 text-xs tabular-nums text-base-content/55"
            aria-live="polite"
            aria-label={
              selectedConflictSets.length > 0
                ? t('scanner:conflict_modal.selected_groups', {
                    count: selectedConflictSets.length,
                  })
                : t('scanner:conflict_modal.group_count', {
                    count: displayedConflictSets.length,
                  })
            }
            title={
              selectedConflictSets.length > 0
                ? t('scanner:conflict_modal.selected_groups', {
                    count: selectedConflictSets.length,
                  })
                : t('scanner:conflict_modal.group_count', {
                    count: displayedConflictSets.length,
                  })
            }
          >
            {selectedConflictSets.length > 0
              ? selectedConflictSets.length
              : displayedConflictSets.length}
          </span>
          {selectedConflictSets.length > 0 && (
            <div className="flex shrink-0 items-center gap-1">
              <button
                type="button"
                className="btn btn-xs btn-ghost px-2"
                onClick={() => void onIgnoreGroups(selectedConflictSets, filter === 'unresolved')}
                disabled={isBusy}
              >
                {t(
                  `scanner:conflict_modal.${
                    filter === 'unresolved' ? 'ignore_selected_short' : 'restore_selected_short'
                  }`,
                  { count: selectedConflictSets.length },
                )}
              </button>
              <button
                type="button"
                className="btn btn-xs btn-ghost px-2"
                onClick={onClearSelection}
                disabled={isInteractionDisabled}
                aria-label={t('scanner:conflict_modal.clear_selection')}
                title={t('scanner:conflict_modal.clear_selection')}
              >
                <X size={14} />
              </button>
            </div>
          )}
          {filter === 'unresolved' && selectedConflictSets.length === 0 && (
            <details className="group relative shrink-0">
              <summary
                className="btn btn-xs btn-ghost btn-square"
                aria-label={t('scanner:conflict_modal.more_actions')}
                title={t('scanner:conflict_modal.more_actions')}
              >
                <MoreHorizontal size={16} />
              </summary>
              <div className="absolute right-0 top-full z-20 mt-1 min-w-48 rounded-md border border-base-content/10 bg-base-100 p-1 shadow-lg">
                <button
                  type="button"
                  className="btn btn-sm w-full justify-start btn-ghost text-warning"
                  onClick={() => {
                    if (
                      window.confirm(
                        t('scanner:conflict_modal.ignore_all_confirm', {
                          count: unresolvedConflictSets.length,
                        }),
                      )
                    ) {
                      void onIgnoreGroups(unresolvedConflictSets, true);
                    }
                  }}
                  disabled={isBusy || unresolvedConflictSets.length === 0}
                >
                  {t('scanner:conflict_modal.ignore_all', {
                    count: unresolvedConflictSets.length,
                  })}
                </button>
              </div>
            </details>
          )}
        </div>
      )}

      <nav
        className="min-h-0 flex-1 overflow-y-auto py-2"
        aria-label={t('scanner:conflict_modal.group_list_label')}
      >
        {visibleConflictSets.length === 0 ? (
          <p className="px-3 py-6 text-center text-sm text-base-content/55" role="status">
            {t('scanner:conflict_modal.search_empty')}
          </p>
        ) : (
          visibleConflictSets.map((group) => {
            const isActive = group.key === activeConflictSet?.key;
            const groupName = getGroupName(group);
            return (
              <div
                key={group.key}
                className={`mb-1 flex min-w-0 items-start gap-2 rounded-md px-2 py-2 ${
                  isActive
                    ? 'bg-base-content/8 ring-1 ring-inset ring-base-content/10'
                    : 'hover:bg-base-content/5'
                }`}
              >
                {filter !== 'resolved' && (
                  <input
                    type="checkbox"
                    className="checkbox checkbox-warning checkbox-xs mt-0.5 shrink-0"
                    checked={selectedGroupKeys.has(group.key)}
                    onChange={(event) => onSelectGroups([group], event.target.checked)}
                    disabled={isInteractionDisabled}
                    aria-label={t('scanner:conflict_modal.select_named_group', {
                      name: groupName,
                    })}
                  />
                )}
                <button
                  type="button"
                  disabled={isInteractionDisabled}
                  onClick={() => onSelectActiveKey(group.key)}
                  title={groupName}
                  aria-current={isActive ? 'true' : undefined}
                  className="min-w-0 flex-1 text-left focus-visible:outline focus-visible:outline-2 focus-visible:outline-warning focus-visible:outline-offset-2"
                >
                  <span className="block truncate text-sm font-medium leading-5 text-base-content">
                    {groupName}
                  </span>
                  <span className="mt-0.5 block truncate text-xs leading-4 text-base-content/55">
                    {t('scanner:conflict_modal.group_summary', {
                      mods: group.modPaths.length,
                      conflicts: group.conflicts.length,
                    })}
                  </span>
                </button>
              </div>
            );
          })
        )}
      </nav>
    </aside>
  );
}
