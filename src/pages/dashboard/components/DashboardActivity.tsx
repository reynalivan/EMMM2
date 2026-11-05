import { Fragment, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import {
  ChevronDown,
  ChevronRight,
  Clock,
  Keyboard,
  Pencil,
  Search,
  Settings,
  X,
} from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useAppStore } from '@/app/store';
import type { GameConfig } from '@/entities/game';
import type { DashboardPayload } from '../model/dashboard';
import type { ActiveKeyBinding, HotkeyConfig, KeyViewerConfig } from '@/entities/settings';
import { useSettings } from '@/entities/settings';
import { ModThumbnail } from '@/entities/mod';
import { formatAppError } from '@/shared/lib/appError';
import { isDemoMode } from '@/shared/lib/appMode';
import { formatRelativeDate } from '../../../shared/lib/utils/formatters';
import VirtualList from '@/shared/ui/components/ui/VirtualList';
import { toast } from '@/shared/ui/toast';
import { DashboardKeybindingInlineEditor } from './DashboardKeybindingEditDialog';

const KEYBINDING_VIRTUALIZATION_THRESHOLD = 80;
const ALL_CLASSIFICATIONS = '__all__';
const UNCLASSIFIED_CLASSIFICATION = '__unclassified__';
const KEYBINDING_DESKTOP_GRID =
  'grid grid-cols-[minmax(5rem,1fr)_minmax(5.5rem,1fr)_minmax(9rem,1.35fr)_minmax(8rem,1.15fr)_minmax(5rem,.8fr)_minmax(5rem,1fr)] items-center gap-1.5 pl-3';
const DEFAULT_KEYBINDINGS_HOTKEYS: HotkeyConfig = {
  enabled: true,
  preset_status_overlay_enabled: false,
  game_notification_overlay_enabled: false,
  safe_mode: 'F5',
  next_preset: 'Ctrl+F5',
  prev_preset: 'Shift+F5',
  toggle_overlay: 'F7',
};
const DEFAULT_KEYVIEWER_CONFIG: KeyViewerConfig = { enabled: true };

interface KeybindingGroup {
  folderPath: string;
  modName: string;
  keybindings: ActiveKeyBinding[];
}

type KeybindingListItem =
  | { type: 'group'; group: KeybindingGroup }
  | {
      type: 'binding';
      keybinding: ActiveKeyBinding;
    };

type EditableFieldName = 'key' | 'back';

function keybindingKey(keybinding: ActiveKeyBinding): string {
  return `${keybinding.folder_path}:${keybinding.section_name}:${keybinding.key ?? ''}:${keybinding.back ?? ''}`;
}

function keybindingListItemKey(item: KeybindingListItem): string {
  return item.type === 'group'
    ? `group:${item.group.folderPath}`
    : `binding:${keybindingKey(item.keybinding)}`;
}

interface DashboardActivityProps {
  activeGame: GameConfig | null;
  keybindings: ActiveKeyBinding[];
  keybindingsLoading: boolean;
  keybindingsError?: boolean;
  recentMods: DashboardPayload['recent_mods'];
}

export function DashboardActivity({
  activeGame,
  keybindings,
  keybindingsLoading,
  keybindingsError = false,
  recentMods,
}: DashboardActivityProps) {
  return (
    <>
      <RecentModsCard recentMods={recentMods} />
      <ActiveKeybindingsCard
        keybindings={keybindings}
        isLoading={keybindingsLoading}
        isError={keybindingsError}
        gameId={activeGame?.id ?? ''}
      />
    </>
  );
}

function RecentModsCard({ recentMods }: { recentMods: DashboardPayload['recent_mods'] }) {
  const { t } = useTranslation(['dashboard', 'common']);

  return (
    <div className="card bg-base-200/50 border border-base-300">
      <div className="card-body">
        <h2 className="card-title text-sm font-semibold text-base-content/70">
          <Clock size={16} className="mr-1" />
          {t('activity.recent_title')}
        </h2>
        {recentMods.length > 0 ? (
          <ul className="space-y-2">
            {recentMods.map((mod) => (
              <li
                key={mod.id}
                className="flex items-center justify-between py-2 px-3 rounded-lg hover:bg-base-300/50 transition-colors"
              >
                <div className="flex min-w-0 items-center gap-3">
                  <ModThumbnail
                    gameId={mod.game_id}
                    folderPath={mod.folder_path}
                    sizeClassName="size-9"
                  />
                  <div className="min-w-0">
                    <p className="text-sm font-medium truncate">{mod.name}</p>
                    <p className="text-xs text-base-content/50">
                      {mod.object_name
                        ? t('activity.category', { category: mod.object_name })
                        : t('activity.uncategorized')}
                    </p>
                  </div>
                </div>
                <span className="text-xs text-base-content/40 whitespace-nowrap ml-3">
                  {formatRelativeDate(mod.indexed_at, t)}
                </span>
              </li>
            ))}
          </ul>
        ) : (
          <p className="text-sm text-base-content/40 py-4 text-center">{t('activity.no_mods')}</p>
        )}
      </div>
    </div>
  );
}

function ActiveKeybindingsCard({
  keybindings,
  isLoading,
  isError,
  gameId,
}: {
  keybindings: ActiveKeyBinding[];
  isLoading: boolean;
  isError: boolean;
  gameId: string;
}) {
  const { t } = useTranslation(['dashboard', 'settings']);
  const { settings, saveHotkeyConfiguration } = useSettings();
  const setWorkspaceView = useAppStore((state) => state.setWorkspaceView);
  const setSettingsTab = useAppStore((state) => state.setSettingsTab);
  const [searchQuery, setSearchQuery] = useState('');
  const [classificationFilter, setClassificationFilter] = useState(ALL_CLASSIFICATIONS);
  const [isSavingKeyviewer, setIsSavingKeyviewer] = useState(false);
  const [editingTarget, setEditingTarget] = useState<{
    gameId: string;
    keybinding: ActiveKeyBinding;
    field: EditableFieldName;
  } | null>(null);
  const canEdit = !isDemoMode && Boolean(gameId);
  const overlayHotkey = settings?.hotkeys?.toggle_overlay?.trim() || 'F7';
  const keyviewerEnabled = settings?.keyviewer?.enabled ?? true;

  useEffect(() => setEditingTarget(null), [gameId]);
  const classifications = useMemo(() => {
    const values = new Set(
      keybindings
        .map((keybinding) => keybinding.object_type)
        .filter((classification): classification is string => Boolean(classification)),
    );
    return [...values].sort((left, right) => left.localeCompare(right));
  }, [keybindings]);
  const normalizedSearch = searchQuery.trim().toLocaleLowerCase();
  const filteredKeybindings = useMemo(
    () =>
      keybindings.filter((keybinding) => {
        const classification = keybinding.object_type?.trim() ?? '';
        const searchableText = [
          keybinding.mod_name,
          keybinding.folder_path,
          classification,
          keybinding.matched_alias_name ?? '',
        ]
          .join(' ')
          .toLocaleLowerCase();
        const matchesSearch = !normalizedSearch || searchableText.includes(normalizedSearch);
        const matchesClassification =
          classificationFilter === ALL_CLASSIFICATIONS ||
          (classificationFilter === UNCLASSIFIED_CLASSIFICATION
            ? classification.length === 0
            : classification === classificationFilter);
        return matchesSearch && matchesClassification;
      }),
    [classificationFilter, keybindings, normalizedSearch],
  );
  const groups = useMemo(() => {
    const grouped = new Map<string, KeybindingGroup>();
    for (const keybinding of filteredKeybindings) {
      let group = grouped.get(keybinding.folder_path);
      if (!group) {
        group = {
          folderPath: keybinding.folder_path,
          modName: keybinding.mod_name,
          keybindings: [],
        };
        grouped.set(keybinding.folder_path, group);
      }
      group.keybindings.push(keybinding);
    }
    return [...grouped.values()].sort(
      (left, right) =>
        left.modName.localeCompare(right.modName) ||
        left.folderPath.localeCompare(right.folderPath),
    );
  }, [filteredKeybindings]);
  const [collapsedGroups, setCollapsedGroups] = useState<ReadonlySet<string>>(() => new Set());
  const virtualizedListFrameRef = useRef<HTMLDivElement>(null);
  const stickyToolbarRef = useRef<HTMLDivElement>(null);
  const [scrollbarWidth, setScrollbarWidth] = useState(0);
  const [stickyToolbarHeight, setStickyToolbarHeight] = useState(48);
  const visibleListItems = useMemo<KeybindingListItem[]>(
    () =>
      groups.flatMap((group) => [
        { type: 'group' as const, group },
        ...(collapsedGroups.has(group.folderPath)
          ? []
          : group.keybindings.map((keybinding) => ({ type: 'binding' as const, keybinding }))),
      ]),
    [collapsedGroups, groups],
  );
  const shouldVirtualize = filteredKeybindings.length > KEYBINDING_VIRTUALIZATION_THRESHOLD;
  const hasActiveFilter = searchQuery.length > 0 || classificationFilter !== ALL_CLASSIFICATIONS;

  useLayoutEffect(() => {
    const toolbar = stickyToolbarRef.current;
    if (!toolbar) return;

    const syncHeight = () => {
      setStickyToolbarHeight((current) =>
        current === toolbar.offsetHeight ? current : toolbar.offsetHeight,
      );
    };
    syncHeight();
    const observer = new ResizeObserver(syncHeight);
    observer.observe(toolbar);
    return () => observer.disconnect();
  }, [isError, isLoading, keybindings.length]);

  useLayoutEffect(() => {
    if (!shouldVirtualize) return;
    const list = virtualizedListFrameRef.current?.querySelector<HTMLElement>('[role="list"]');
    if (!list) return;

    const syncScrollbarWidth = () => {
      const nextWidth = Math.max(0, list.offsetWidth - list.clientWidth);
      setScrollbarWidth((current) => (current === nextWidth ? current : nextWidth));
    };

    syncScrollbarWidth();
    const observer = new ResizeObserver(syncScrollbarWidth);
    observer.observe(list);
    if (list.firstElementChild) observer.observe(list.firstElementChild);
    return () => observer.disconnect();
  }, [shouldVirtualize, visibleListItems.length]);

  function toggleGroup(folderPath: string) {
    setCollapsedGroups((current) => {
      const next = new Set(current);
      if (next.has(folderPath)) next.delete(folderPath);
      else next.add(folderPath);
      return next;
    });
  }

  function openBindingEditor(keybinding: ActiveKeyBinding, field: EditableFieldName) {
    setEditingTarget({ gameId, keybinding, field });
  }

  async function handleKeyviewerToggle(enabled: boolean) {
    if (!settings || isSavingKeyviewer) return;
    setIsSavingKeyviewer(true);
    try {
      await saveHotkeyConfiguration(
        settings.revision ?? 0,
        { ...DEFAULT_KEYBINDINGS_HOTKEYS, ...settings.hotkeys },
        { ...DEFAULT_KEYVIEWER_CONFIG, ...settings.keyviewer, enabled },
      );
      toast.success(t('settings:hotkeys.save_success'));
    } catch (error) {
      toast.error(t('settings:hotkeys.save_failed', { error: formatAppError(error) }));
    } finally {
      setIsSavingKeyviewer(false);
    }
  }

  return (
    <section className="min-w-0">
      <div className="flex min-w-0 flex-col gap-2 px-4 py-4 sm:px-8">
        {(isLoading || isError || keybindings.length === 0) && (
          <h2 className="card-title text-sm font-semibold text-base-content/70">
            <Keyboard size={16} className="mr-1" />
            {t('keys.title')}
            {keybindings.length > 0 && (
              <span className="badge badge-sm badge-ghost ml-1">{keybindings.length}</span>
            )}
          </h2>
        )}
        {isLoading ? (
          <div
            role="status"
            aria-label={t('keys.loading')}
            aria-busy="true"
            className="space-y-3 py-4"
          >
            {[0, 1, 2].map((row) => (
              <div key={row} aria-hidden="true" className="flex items-center gap-3">
                <div className="skeleton size-9 shrink-0 motion-reduce:animate-none" />
                <div className="skeleton h-5 flex-1 motion-reduce:animate-none" />
              </div>
            ))}
            <span className="sr-only">{t('keys.loading')}</span>
          </div>
        ) : isError ? (
          <p role="alert" className="text-sm text-base-content/70 py-4">
            {t('keys.load_error')}
          </p>
        ) : keybindings.length > 0 ? (
          <>
            <div
              ref={stickyToolbarRef}
              className="sticky top-[var(--workspace-topbar-height)] z-40 flex flex-wrap items-center gap-2 bg-base-200 px-3 py-2"
            >
              <h2 className="card-title shrink-0 text-sm font-semibold text-base-content/70">
                <Keyboard size={16} className="mr-1" />
                {t('keys.title')}
                {keybindings.length > 0 && (
                  <span className="badge badge-sm badge-ghost ml-1">
                    {filteredKeybindings.length}
                  </span>
                )}
              </h2>
              <label className="input input-sm flex min-w-0 flex-1 items-center gap-2">
                <Search size={15} aria-hidden="true" className="text-base-content/50" />
                <span className="sr-only">{t('keys.search_label')}</span>
                <input
                  type="search"
                  value={searchQuery}
                  onChange={(event) => setSearchQuery(event.target.value)}
                  placeholder={t('keys.search_placeholder')}
                  aria-label={t('keys.search_label')}
                  className="min-w-0 grow"
                />
              </label>
              <label className="select select-sm w-full shrink-0 sm:w-40">
                <span className="sr-only">{t('keys.filter_label')}</span>
                <select
                  value={classificationFilter}
                  onChange={(event) => setClassificationFilter(event.target.value)}
                  aria-label={t('keys.filter_label')}
                >
                  <option value={ALL_CLASSIFICATIONS}>{t('keys.filter_all')}</option>
                  {classifications.map((classification) => (
                    <option key={classification} value={classification}>
                      {classification}
                    </option>
                  ))}
                  <option value={UNCLASSIFIED_CLASSIFICATION}>
                    {t('keys.filter_unclassified')}
                  </option>
                </select>
              </label>
              {hasActiveFilter && (
                <button
                  type="button"
                  className="btn btn-ghost btn-sm self-start sm:self-auto"
                  onClick={() => {
                    setSearchQuery('');
                    setClassificationFilter(ALL_CLASSIFICATIONS);
                  }}
                  aria-label={t('keys.clear_filters')}
                >
                  <X size={15} aria-hidden="true" />
                  {t('keys.clear_filters')}
                </button>
              )}
              <div className="flex shrink-0 items-center gap-2 rounded-md border border-base-content/10 bg-base-100 px-2 py-1">
                <span className="text-xs text-base-content/60">{t('keys.keyviewer_hint')}</span>
                <kbd className="kbd kbd-xs font-mono">{overlayHotkey}</kbd>
                <input
                  type="checkbox"
                  className="toggle toggle-xs toggle-primary"
                  checked={keyviewerEnabled}
                  disabled={!settings || isSavingKeyviewer || isDemoMode}
                  aria-label={t('keys.keyviewer_toggle')}
                  title={t('keys.keyviewer_toggle')}
                  onChange={(event) => void handleKeyviewerToggle(event.target.checked)}
                />
                <button
                  type="button"
                  className="btn btn-ghost btn-xs btn-square"
                  aria-label={t('keys.keyviewer_settings')}
                  title={t('keys.keyviewer_settings')}
                  onClick={() => {
                    setSettingsTab('hotkeys');
                    setWorkspaceView('settings');
                  }}
                >
                  <Settings size={14} aria-hidden="true" />
                </button>
              </div>
            </div>
            {filteredKeybindings.length === 0 ? (
              <p className="text-sm text-base-content/40 py-4 text-center">
                {t('keys.no_matches')}
              </p>
            ) : (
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
                            onToggle={() => toggleGroup(item.group.folderPath)}
                            variant="mobile"
                          />
                        ) : (
                          <ActiveKeybindingMobileCard
                            gameId={gameId}
                            keybinding={item.keybinding}
                            canEdit={canEdit}
                            onEditField={(field) => openBindingEditor(item.keybinding, field)}
                            editingField={getEditingField(editingTarget, gameId, item.keybinding)}
                            onCancelEdit={() => setEditingTarget(null)}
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
                          onToggle={() => toggleGroup(group.folderPath)}
                          variant="mobile"
                        />
                        {!collapsedGroups.has(group.folderPath) &&
                          group.keybindings.map((keybinding) => (
                            <ActiveKeybindingMobileCard
                              gameId={gameId}
                              key={keybindingKey(keybinding)}
                              keybinding={keybinding}
                              canEdit={canEdit}
                              onEditField={(field) => openBindingEditor(keybinding, field)}
                              editingField={getEditingField(editingTarget, gameId, keybinding)}
                              onCancelEdit={() => setEditingTarget(null)}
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
                        className={`${KEYBINDING_DESKTOP_GRID} sticky z-50 shrink-0 rounded-t-lg border-b border-base-300 bg-base-200 py-2 text-xs font-medium text-base-content/65`}
                        style={{
                          paddingRight: `calc(0.75rem + ${scrollbarWidth}px)`,
                          top: `calc(var(--workspace-topbar-height) + ${stickyToolbarHeight}px)`,
                        }}
                      >
                        <span>{t('keys.table_mod')}</span>
                        <span>{t('keys.table_section')}</span>
                        <span>{t('keys.table_key')}</span>
                        <span>{t('keys.table_back')}</span>
                        <span>{t('keys.table_control')}</span>
                        <span>{t('keys.table_values')}</span>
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
                        stickyItemOffset="2rem"
                        stickyItemContent={(item) => {
                          const group =
                            item.type === 'group'
                              ? item.group
                              : groups.find(
                                  (entry) => entry.folderPath === item.keybinding.folder_path,
                                );
                          if (!group) return null;

                          return (
                            <div className="border-b border-base-300 bg-base-200 shadow-sm">
                              <KeybindingGroupHeader
                                gameId={gameId}
                                group={group}
                                collapsed={collapsedGroups.has(group.folderPath)}
                                onToggle={() => toggleGroup(group.folderPath)}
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
                              onToggle={() => toggleGroup(item.group.folderPath)}
                              variant="desktop"
                            />
                          ) : (
                            <ActiveKeybindingDesktopRow
                              gameId={gameId}
                              keybinding={item.keybinding}
                              canEdit={canEdit}
                              onEditField={(field) => openBindingEditor(item.keybinding, field)}
                              editingField={getEditingField(editingTarget, gameId, item.keybinding)}
                              onCancelEdit={() => setEditingTarget(null)}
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
                            <th>{t('keys.table_section')}</th>
                            <th>{t('keys.table_key')}</th>
                            <th>{t('keys.table_back')}</th>
                            <th>{t('keys.table_control')}</th>
                            <th>{t('keys.table_values')}</th>
                          </tr>
                        </thead>
                        <tbody>
                          {groups.map((group) => (
                            <Fragment key={group.folderPath}>
                              <tr>
                                <th colSpan={6} className="sticky top-6 z-10 bg-base-200/95 p-0">
                                  <KeybindingGroupHeader
                                    gameId={gameId}
                                    group={group}
                                    collapsed={collapsedGroups.has(group.folderPath)}
                                    onToggle={() => toggleGroup(group.folderPath)}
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
                                    onEditField={(field) => openBindingEditor(keybinding, field)}
                                    editingField={getEditingField(
                                      editingTarget,
                                      gameId,
                                      keybinding,
                                    )}
                                    onCancelEdit={() => setEditingTarget(null)}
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
            )}
          </>
        ) : (
          <p className="text-sm text-base-content/40 py-4 text-center">{t('keys.no_bindings')}</p>
        )}
      </div>
    </section>
  );
}

function getEditingField(
  target: { gameId: string; keybinding: ActiveKeyBinding; field: EditableFieldName } | null,
  gameId: string,
  keybinding: ActiveKeyBinding,
): EditableFieldName | null {
  return target?.gameId === gameId && keybindingKey(target.keybinding) === keybindingKey(keybinding)
    ? target.field
    : null;
}

function KeybindingGroupHeader({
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
      <span className="min-w-0 flex-1 truncate text-sm font-medium" title={group.modName}>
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

function ActiveKeybindingTableRow({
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
    <tr>
      <td className="max-w-48 pl-8">
        <KeybindingCatalogMetadata keybinding={keybinding} />
      </td>
      <td className="text-base-content/60">{keybinding.section_name}</td>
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
      <td>
        <span className="badge badge-ghost badge-xs">
          {t(`keys.control_kind.${keybinding.control_kind}`)}
        </span>
      </td>
      <td
        className="max-w-40 truncate text-base-content/60"
        title={keybinding.value_summary ?? undefined}
      >
        {keybinding.value_summary ?? '-'}
      </td>
    </tr>
  );
}

function ActiveKeybindingDesktopRow({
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
    <article
      className={`${KEYBINDING_DESKTOP_GRID} min-h-10 border-b border-base-300 py-1 pr-3 text-xs last:border-b-0`}
    >
      <div className="min-w-0 pl-6">
        <KeybindingCatalogMetadata keybinding={keybinding} />
      </div>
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
      <span className="badge badge-ghost badge-xs w-fit">
        {t(`keys.control_kind.${keybinding.control_kind}`)}
      </span>
      <span className="truncate text-base-content/60" title={keybinding.value_summary ?? undefined}>
        {keybinding.value_summary ?? '-'}
      </span>
    </article>
  );
}

function ActiveKeybindingMobileCard({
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
