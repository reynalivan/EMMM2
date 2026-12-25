import { useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { Keyboard } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useAppStore } from '@/app/store';
import type { ActiveKeyBinding, HotkeyConfig, KeyViewerConfig } from '@/entities/settings';
import type { KeyViewerRuntimeDiagnostics } from '@/shared/api/tauri/bindings.gen';
import { useSettings } from '@/entities/settings';
import { formatAppError } from '@/shared/lib/appError';
import { isDemoMode } from '@/shared/lib/appMode';
import { findSharedKeys, matchesBindingQuery } from '@/shared/lib/keybindingDisplay';
import { toast } from '@/shared/ui/toast';
import { ActiveKeybindingsListViews } from './ActiveKeybindingsListViews';
import {
  ActiveKeybindingsToolbar,
  ALL_CLASSIFICATIONS,
  UNCLASSIFIED_CLASSIFICATION,
} from './ActiveKeybindingsToolbar';
import {
  type EditableFieldName,
  type KeybindingGroup,
  type KeybindingListItem,
} from './activeKeybindingsModel';

const KEYBINDING_VIRTUALIZATION_THRESHOLD = 80;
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

export function ActiveKeybindingsCard({
  keybindings,
  isLoading,
  isError,
  keyviewerRuntime,
  gameId,
}: {
  keybindings: ActiveKeyBinding[];
  isLoading: boolean;
  isError: boolean;
  keyviewerRuntime?: KeyViewerRuntimeDiagnostics;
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
  const visibleKeybindings = useMemo(
    () => keybindings.filter((entry) => Boolean(entry.key?.trim() || entry.back?.trim())),
    [keybindings],
  );
  const classifications = useMemo(() => {
    const values = new Set(
      visibleKeybindings
        .map((keybinding) => keybinding.object_type)
        .filter((classification): classification is string => Boolean(classification)),
    );
    return [...values].sort((left, right) => left.localeCompare(right));
  }, [visibleKeybindings]);
  const hasUnclassified = useMemo(
    () => visibleKeybindings.some((keybinding) => !keybinding.object_type?.trim()),
    [visibleKeybindings],
  );
  const showClassificationFilter =
    classificationFilter !== ALL_CLASSIFICATIONS ||
    classifications.length > 1 ||
    (classifications.length === 1 && hasUnclassified);
  const sharedKeys = useMemo(() => findSharedKeys(visibleKeybindings), [visibleKeybindings]);
  const normalizedSearch = searchQuery.trim().toLocaleLowerCase();
  const filteredKeybindings = useMemo(
    () =>
      visibleKeybindings.filter((keybinding) => {
        const classification = keybinding.object_type?.trim() ?? '';
        const matchesSearch = matchesBindingQuery(keybinding, normalizedSearch);
        const matchesClassification =
          classificationFilter === ALL_CLASSIFICATIONS ||
          (classificationFilter === UNCLASSIFIED_CLASSIFICATION
            ? classification.length === 0
            : classification === classificationFilter);
        return matchesSearch && matchesClassification;
      }),
    [classificationFilter, visibleKeybindings, normalizedSearch],
  );
  const groups = useMemo(() => {
    const grouped = new Map<string, KeybindingGroup>();
    for (const keybinding of filteredKeybindings) {
      let group = grouped.get(keybinding.folder_path);
      if (!group) {
        group = {
          folderPath: keybinding.folder_path,
          modName: keybinding.mod_name,
          objectType: keybinding.object_type,
          alias: keybinding.matched_alias_name,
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
  const virtualizedTableHeaderRef = useRef<HTMLDivElement>(null);
  const [scrollbarWidth, setScrollbarWidth] = useState(0);
  const [stickyToolbarHeight, setStickyToolbarHeight] = useState(48);
  const [stickyGroupOffset, setStickyGroupOffset] = useState(0);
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
  }, [isError, isLoading, visibleKeybindings.length]);

  useLayoutEffect(() => {
    if (!shouldVirtualize) return;
    const list = virtualizedListFrameRef.current?.querySelector<HTMLElement>('[role="list"]');
    const tableHeader = virtualizedTableHeaderRef.current;
    const scrollOwner = stickyToolbarRef.current?.closest('.workspace-scroll-owner');
    if (!list || !tableHeader || !scrollOwner) return;

    let frameId: number | null = null;
    const syncMeasurements = () => {
      frameId = null;
      const nextWidth = Math.max(0, list.offsetWidth - list.clientWidth);
      setScrollbarWidth((current) => (current === nextWidth ? current : nextWidth));
      const nextGroupOffset = Math.max(
        0,
        Math.ceil(
          tableHeader.getBoundingClientRect().bottom - list.getBoundingClientRect().top - 2,
        ),
      );
      setStickyGroupOffset((current) => (current === nextGroupOffset ? current : nextGroupOffset));
    };

    const scheduleSyncMeasurements = () => {
      if (frameId !== null) return;
      frameId = window.requestAnimationFrame(syncMeasurements);
    };

    syncMeasurements();
    scrollOwner.addEventListener('scroll', scheduleSyncMeasurements, { passive: true });
    window.addEventListener('resize', scheduleSyncMeasurements);
    const observer = new ResizeObserver(scheduleSyncMeasurements);
    observer.observe(list);
    observer.observe(tableHeader);
    if (stickyToolbarRef.current) observer.observe(stickyToolbarRef.current);
    return () => {
      if (frameId !== null) window.cancelAnimationFrame(frameId);
      scrollOwner.removeEventListener('scroll', scheduleSyncMeasurements);
      window.removeEventListener('resize', scheduleSyncMeasurements);
      observer.disconnect();
    };
  }, [shouldVirtualize, stickyToolbarHeight, visibleListItems.length]);

  function toggleGroup(folderPath: string) {
    setCollapsedGroups((current) => {
      const next = new Set(current);
      if (next.has(folderPath)) next.delete(folderPath);
      else next.add(folderPath);
      return next;
    });
  }

  const allGroupsCollapsed =
    groups.length > 0 && groups.every((group) => collapsedGroups.has(group.folderPath));

  function toggleAllGroups() {
    setCollapsedGroups(
      allGroupsCollapsed ? new Set() : new Set(groups.map((group) => group.folderPath)),
    );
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
      <div className="flex min-w-0 flex-col gap-2 py-4">
        {(isLoading || isError || visibleKeybindings.length === 0) && (
          <h2 className="card-title text-sm font-semibold text-base-content/70">
            <Keyboard size={16} className="mr-1" />
            {t('keys.title')}
            {visibleKeybindings.length > 0 && (
              <span className="badge badge-sm badge-ghost ml-1">{visibleKeybindings.length}</span>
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
        ) : visibleKeybindings.length > 0 ? (
          <>
            <ActiveKeybindingsToolbar
              toolbarRef={stickyToolbarRef}
              filteredCount={filteredKeybindings.length}
              totalCount={visibleKeybindings.length}
              searchQuery={searchQuery}
              onSearchChange={setSearchQuery}
              classificationFilter={classificationFilter}
              onClassificationChange={setClassificationFilter}
              classifications={classifications}
              showClassificationFilter={showClassificationFilter}
              hasActiveFilter={hasActiveFilter}
              onClearFilters={() => {
                setSearchQuery('');
                setClassificationFilter(ALL_CLASSIFICATIONS);
              }}
              groupCount={groups.length}
              allGroupsCollapsed={allGroupsCollapsed}
              onToggleAllGroups={toggleAllGroups}
              keyviewerRuntime={keyviewerRuntime}
              overlayHotkey={overlayHotkey}
              keyviewerEnabled={keyviewerEnabled}
              keyviewerDisabled={!settings || isSavingKeyviewer || isDemoMode}
              onToggleKeyviewer={(enabled) => void handleKeyviewerToggle(enabled)}
              onOpenKeyviewerSettings={() => {
                setSettingsTab('keyviewer');
                setWorkspaceView('settings');
              }}
            />
            {filteredKeybindings.length === 0 ? (
              <p className="text-sm text-base-content/40 py-4 text-center">
                {t('keys.no_matches')}
              </p>
            ) : (
              <ActiveKeybindingsListViews
                gameId={gameId}
                canEdit={canEdit}
                shouldVirtualize={shouldVirtualize}
                groups={groups}
                visibleListItems={visibleListItems}
                collapsedGroups={collapsedGroups}
                editingTarget={editingTarget}
                virtualizedListFrameRef={virtualizedListFrameRef}
                virtualizedTableHeaderRef={virtualizedTableHeaderRef}
                scrollbarWidth={scrollbarWidth}
                stickyToolbarHeight={stickyToolbarHeight}
                stickyGroupOffset={stickyGroupOffset}
                sharedKeys={sharedKeys}
                showSharedCount={false}
                onToggleGroup={toggleGroup}
                onEditField={openBindingEditor}
                onCancelEdit={() => setEditingTarget(null)}
              />
            )}
          </>
        ) : (
          <p className="text-sm text-base-content/40 py-4 text-center">{t('keys.no_bindings')}</p>
        )}
      </div>
    </section>
  );
}
