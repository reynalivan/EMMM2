import type { RefObject } from 'react';
import { ChevronsDownUp, ChevronsUpDown, Keyboard, Search, Settings, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { KeyViewerRuntimeDiagnostics } from '@/shared/api/tauri/bindings.gen';

export const ALL_CLASSIFICATIONS = '__all__';
export const UNCLASSIFIED_CLASSIFICATION = '__unclassified__';

interface ActiveKeybindingsToolbarProps {
  toolbarRef: RefObject<HTMLDivElement | null>;
  filteredCount: number;
  totalCount: number;
  searchQuery: string;
  onSearchChange: (value: string) => void;
  classificationFilter: string;
  onClassificationChange: (value: string) => void;
  classifications: string[];
  showClassificationFilter?: boolean;
  hasActiveFilter: boolean;
  onClearFilters: () => void;
  overlayHotkey: string;
  keyviewerEnabled: boolean;
  keyviewerDisabled: boolean;
  keyviewerRuntime?: KeyViewerRuntimeDiagnostics;
  groupCount?: number;
  allGroupsCollapsed?: boolean;
  onToggleAllGroups?: () => void;
  onToggleKeyviewer: (enabled: boolean) => void;
  onOpenKeyviewerSettings: () => void;
}

export function ActiveKeybindingsToolbar({
  toolbarRef,
  filteredCount,
  totalCount,
  searchQuery,
  onSearchChange,
  classificationFilter,
  onClassificationChange,
  classifications,
  showClassificationFilter = true,
  hasActiveFilter,
  onClearFilters,
  overlayHotkey,
  keyviewerEnabled,
  keyviewerDisabled,
  keyviewerRuntime,
  groupCount = 0,
  allGroupsCollapsed = false,
  onToggleAllGroups,
  onToggleKeyviewer,
  onOpenKeyviewerSettings,
}: ActiveKeybindingsToolbarProps) {
  const { t } = useTranslation(['dashboard']);
  const reloadStatusLabel =
    keyviewerEnabled && keyviewerRuntime?.reload === 'manual'
      ? t('keys.keyviewer_status_reload', {
          binding: keyviewerRuntime.reload_binding ?? 'F10',
        })
      : null;
  const statusDot = !keyviewerEnabled
    ? null
    : reloadStatusLabel
      ? null
      : keyviewerRuntime?.publication === 'published' ||
          keyviewerRuntime?.publication === 'unchanged'
        ? { color: 'bg-success', label: t('keys.keyviewer_status_ready') }
        : keyviewerRuntime
          ? { color: 'bg-base-content/30', label: t('keys.keyviewer_status_pending') }
          : null;
  const CollapseIcon = allGroupsCollapsed ? ChevronsUpDown : ChevronsDownUp;

  return (
    <div
      ref={toolbarRef}
      className="sticky top-[var(--workspace-topbar-height)] z-40 flex flex-wrap items-center gap-2 bg-base-200 px-3 py-2"
    >
      <h2 className="card-title shrink-0 text-sm font-semibold text-base-content/70">
        <Keyboard size={16} className="mr-1" />
        {t('keys.title')}
        {totalCount > 0 && <span className="badge badge-sm badge-ghost ml-1">{filteredCount}</span>}
      </h2>
      <label className="input input-sm flex min-w-0 flex-1 items-center gap-2">
        <Search size={15} aria-hidden="true" className="text-base-content/50" />
        <span className="sr-only">{t('keys.search_label')}</span>
        <input
          type="search"
          value={searchQuery}
          onChange={(event) => onSearchChange(event.target.value)}
          placeholder={t('keys.search_placeholder')}
          aria-label={t('keys.search_label')}
          className="min-w-0 grow"
        />
      </label>
      {showClassificationFilter && (
        <label className="select select-sm w-full shrink-0 sm:w-40">
          <span className="sr-only">{t('keys.filter_label')}</span>
          <select
            value={classificationFilter}
            onChange={(event) => onClassificationChange(event.target.value)}
            aria-label={t('keys.filter_label')}
          >
            <option value={ALL_CLASSIFICATIONS}>{t('keys.filter_all')}</option>
            {classifications.map((classification) => (
              <option key={classification} value={classification}>
                {classification}
              </option>
            ))}
            <option value={UNCLASSIFIED_CLASSIFICATION}>{t('keys.filter_unclassified')}</option>
          </select>
        </label>
      )}
      {hasActiveFilter && (
        <button
          type="button"
          className="btn btn-ghost btn-sm self-start sm:self-auto"
          onClick={onClearFilters}
          aria-label={t('keys.clear_filters')}
        >
          <X size={15} aria-hidden="true" />
          {t('keys.clear_filters')}
        </button>
      )}
      {onToggleAllGroups && groupCount > 1 && (
        <button
          type="button"
          className="btn btn-ghost btn-xs btn-square shrink-0"
          aria-label={t(allGroupsCollapsed ? 'keys.expand_all' : 'keys.collapse_all')}
          title={t(allGroupsCollapsed ? 'keys.expand_all' : 'keys.collapse_all')}
          onClick={onToggleAllGroups}
        >
          <CollapseIcon size={14} aria-hidden="true" />
        </button>
      )}
      <div className="flex shrink-0 items-center gap-2 rounded-md border border-base-content/10 bg-base-100 px-2 py-1">
        <span className="text-xs text-base-content/60" title={t('keys.keyviewer_hint')}>
          {t('keys.overlay_short')}
        </span>
        <kbd className="kbd kbd-xs font-mono">{overlayHotkey}</kbd>
        {reloadStatusLabel ? (
          <span className="badge badge-warning badge-xs">{reloadStatusLabel}</span>
        ) : statusDot ? (
          <span
            className={`size-2 shrink-0 rounded-full ${statusDot.color}`}
            role="img"
            aria-label={statusDot.label}
            title={statusDot.label}
          />
        ) : null}
        <input
          type="checkbox"
          className="toggle toggle-xs toggle-primary"
          checked={keyviewerEnabled}
          disabled={keyviewerDisabled}
          aria-label={t('keys.keyviewer_toggle')}
          title={t('keys.keyviewer_toggle')}
          onChange={(event) => onToggleKeyviewer(event.target.checked)}
        />
        <button
          type="button"
          className="btn btn-ghost btn-xs btn-square"
          aria-label={t('keys.keyviewer_settings')}
          title={t('keys.keyviewer_settings')}
          onClick={onOpenKeyviewerSettings}
        >
          <Settings size={14} aria-hidden="true" />
        </button>
      </div>
    </div>
  );
}
