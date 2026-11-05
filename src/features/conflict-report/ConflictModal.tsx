import { useDialogSync } from '../../shared/lib/hooks/useDialogSync';
import { AlertTriangle, MoreHorizontal, Search, X } from 'lucide-react';
import { useEffect, useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { ConflictInfo } from '@/entities/workspace';
import {
  useBulkToggle,
  useSetActiveModConflictGroupsIgnored,
} from '@/features/mod-runtime/@x/conflict-report';
import { commands } from '../../shared/api/tauri/bindings';
import { formatAppError } from '../../shared/lib/appError';
import ConflictGroupCard from './ConflictGroupCard';
import { confirmedDisabledPaths, isConflictGroupResolved } from './conflictApplyResult';
import {
  chooseConflictModSetWinner,
  groupConflictsByModSet,
  setModDecision,
  summarizeConflictResolution,
  type ConflictDecisions,
  type ConflictModSet,
} from './conflictResolution';

type ConflictFilter = 'unresolved' | 'resolved' | 'ignored';

const EMPTY_IGNORED_GROUP_KEYS: ReadonlySet<string> = new Set();

function getModName(path: string): string {
  return path.split(/[\\/]/).pop() || path;
}

function getConflictGroupName(group: ConflictModSet): string {
  return group.modPaths.map(getModName).join(' / ');
}

interface ConflictModalProps {
  open: boolean;
  onClose: () => void;
  conflicts: ConflictInfo[];
  gameId: string;
  refreshConflicts?: () => Promise<ConflictInfo[]>;
  ignoredGroupKeys?: ReadonlySet<string>;
  isIgnoredGroupsLoading?: boolean;
  ignoredGroupsError?: unknown;
  onRetryIgnoredGroups?: () => void;
}

export default function ConflictModal({
  open,
  onClose,
  conflicts,
  gameId,
  refreshConflicts,
  ignoredGroupKeys = EMPTY_IGNORED_GROUP_KEYS,
  isIgnoredGroupsLoading = false,
  ignoredGroupsError,
  onRetryIgnoredGroups,
}: ConflictModalProps) {
  const { t } = useTranslation(['scanner', 'common']);
  const dialogRef = useRef<HTMLDialogElement>(null);
  const bulkToggle = useBulkToggle();
  const ignoredGroupsMutation = useSetActiveModConflictGroupsIgnored();
  const [decisions, setDecisions] = useState<ConflictDecisions>(new Map());
  const [activeKey, setActiveKey] = useState<string | null>(null);
  const [appliedKeys, setAppliedKeys] = useState<ReadonlySet<string>>(new Set());
  const [appliedGroups, setAppliedGroups] = useState<ConflictModSet[]>([]);
  const [appliedPaths, setAppliedPaths] = useState<ReadonlySet<string>>(new Set());
  const [refreshRequired, setRefreshRequired] = useState(false);
  const [isSubmitting, setIsSubmitting] = useState(false);
  const [pathErrors, setPathErrors] = useState<ReadonlyMap<string, string>>(new Map());
  const [actionError, setActionError] = useState<string | null>(null);
  const [filter, setFilter] = useState<ConflictFilter>('unresolved');
  const [selectedGroupKeys, setSelectedGroupKeys] = useState<ReadonlySet<string>>(new Set());
  const [groupSearch, setGroupSearch] = useState('');

  useDialogSync(dialogRef, open);

  useEffect(() => {
    if (!open) return;
    const currentKeys = new Set(groupConflictsByModSet(conflicts).map((group) => group.key));
    setAppliedKeys((current) => new Set([...current].filter((key) => !currentKeys.has(key))));
    setAppliedGroups((current) => current.filter((group) => !currentKeys.has(group.key)));
  }, [conflicts, open]);

  useEffect(() => {
    if (open) return;
    setDecisions(new Map());
    setActiveKey(null);
    setAppliedKeys(new Set());
    setAppliedGroups([]);
    setAppliedPaths(new Set());
    setRefreshRequired(false);
    setPathErrors(new Map());
    setActionError(null);
    setFilter('unresolved');
    setSelectedGroupKeys(new Set());
    setGroupSearch('');
  }, [open]);

  const conflictSets = useMemo(() => groupConflictsByModSet(conflicts), [conflicts]);
  const unresolvedConflictSets = useMemo(
    () =>
      conflictSets.filter(
        (conflictSet) =>
          !ignoredGroupKeys.has(conflictSet.key) && !appliedKeys.has(conflictSet.key),
      ),
    [conflictSets, ignoredGroupKeys, appliedKeys],
  );
  const ignoredConflictSets = useMemo(
    () => conflictSets.filter((conflictSet) => ignoredGroupKeys.has(conflictSet.key)),
    [conflictSets, ignoredGroupKeys],
  );
  const resolvedConflictSets = useMemo(() => appliedGroups, [appliedGroups]);
  const displayedConflictSets =
    filter === 'unresolved'
      ? unresolvedConflictSets
      : filter === 'resolved'
        ? resolvedConflictSets
        : ignoredConflictSets;
  const normalizedSearch = groupSearch.trim().toLocaleLowerCase();
  const visibleConflictSets = normalizedSearch
    ? displayedConflictSets.filter((group) =>
        getConflictGroupName(group).toLocaleLowerCase().includes(normalizedSearch),
      )
    : displayedConflictSets;
  const activeConflictSet =
    visibleConflictSets.find((group) => group.key === activeKey) ?? visibleConflictSets[0];
  const summary = useMemo(
    () => summarizeConflictResolution(activeConflictSet?.conflicts ?? [], decisions),
    [decisions, activeConflictSet],
  );
  const isBusy = isSubmitting || bulkToggle.isPending || ignoredGroupsMutation.isPending;
  const isInteractionDisabled = isBusy || refreshRequired;
  const hasPendingChoices = [...decisions].some(
    ([path, decision]) => decision === 'disable' && !appliedPaths.has(path),
  );
  const pendingDisableCount = summary.disablePaths.filter((path) => !appliedPaths.has(path)).length;
  const allDisplayedSelected =
    visibleConflictSets.length > 0 &&
    visibleConflictSets.every((conflictSet) => selectedGroupKeys.has(conflictSet.key));

  const handleClose = () => {
    if (isBusy) return;
    if (hasPendingChoices && !window.confirm(t('scanner:conflict_modal.discard_choices_confirm')))
      return;
    setDecisions(new Map());
    setActiveKey(null);
    setAppliedKeys(new Set());
    setAppliedGroups([]);
    setAppliedPaths(new Set());
    setRefreshRequired(false);
    setPathErrors(new Map());
    setActionError(null);
    setFilter('unresolved');
    setSelectedGroupKeys(new Set());
    setGroupSearch('');
    onClose();
  };

  const handleOpenFolder = async (path: string) => {
    setActionError(null);
    try {
      await commands.openInExplorer(gameId, path);
    } catch (error) {
      setActionError(
        t('scanner:conflict_modal.open_failed', {
          error: formatAppError(error),
        }),
      );
    }
  };

  const handleIgnoreGroups = async (groups: ConflictModSet[], ignored: boolean) => {
    if (isInteractionDisabled || groups.length === 0) return;

    setActionError(null);
    try {
      await ignoredGroupsMutation.mutateAsync({
        gameId,
        modPathGroups: groups.map((group) => group.modPaths),
        ignored,
      });
      const groupPaths = new Set(groups.flatMap((group) => group.modPaths));
      const affectedKeys = new Set(groups.map((group) => group.key));
      const otherPaths = new Set(
        unresolvedConflictSets
          .filter((group) => !affectedKeys.has(group.key))
          .flatMap((group) => group.modPaths),
      );
      setDecisions(
        (current) =>
          new Map([...current].filter(([path]) => !groupPaths.has(path) || otherPaths.has(path))),
      );
      setPathErrors((current) => new Map([...current].filter(([path]) => !groupPaths.has(path))));
      setSelectedGroupKeys((current) => {
        const next = new Set(current);
        for (const group of groups) {
          next.delete(group.key);
        }
        return next;
      });
    } catch (error) {
      setActionError(
        t('scanner:conflict_modal.ignore_failed', {
          error: formatAppError(error),
        }),
      );
    }
  };

  const synchronizeConflicts = async () => {
    const latest = await (refreshConflicts
      ? refreshConflicts()
      : commands.getActiveModConflicts(gameId));
    const remaining = groupConflictsByModSet(latest);
    const remainingPaths = new Set(remaining.flatMap((group) => group.modPaths));
    setDecisions((current) => new Map([...current].filter(([path]) => remainingPaths.has(path))));
    const completed = unresolvedConflictSets.filter((group) =>
      isConflictGroupResolved(group.modPaths, remaining),
    );
    setAppliedKeys((current) => new Set([...current, ...completed.map((group) => group.key)]));
    setAppliedGroups((current) => [
      ...current.filter((group) => !completed.some((item) => item.key === group.key)),
      ...completed,
    ]);
    setRefreshRequired(false);
    return remaining;
  };

  const advanceFromConflictSet = (conflictSet: ConflictModSet) => {
    const currentIndex = visibleConflictSets.findIndex((group) => group.key === conflictSet.key);
    const nextGroup =
      visibleConflictSets[currentIndex + 1] ??
      visibleConflictSets.find((group) => group.key !== conflictSet.key);
    setActiveKey(nextGroup?.key ?? null);
  };

  const markConflictSetApplied = (conflictSet: ConflictModSet) => {
    setAppliedKeys((current) => new Set([...current, conflictSet.key]));
    setAppliedGroups((current) => [
      ...current.filter((group) => group.key !== conflictSet.key),
      conflictSet,
    ]);
  };

  const retryRefresh = async () => {
    setIsSubmitting(true);
    setActionError(null);
    try {
      const remaining = await synchronizeConflicts();
      if (
        activeConflictSet &&
        summary.disablePaths.every((path) => appliedPaths.has(path)) &&
        !isConflictGroupResolved(activeConflictSet.modPaths, remaining)
      ) {
        setRefreshRequired(true);
        setActionError(t('scanner:conflict_modal.refresh_pending'));
      }
    } catch (error) {
      setActionError(t('scanner:conflict_modal.refresh_failed', { error: formatAppError(error) }));
    } finally {
      setIsSubmitting(false);
    }
  };

  const applyDisabledPaths = async (conflictSet: ConflictModSet, paths: readonly string[]) => {
    const pendingPaths = paths.filter((path) => !appliedPaths.has(path));
    if (isBusy) return;
    if (pendingPaths.length === 0) {
      if (paths.length > 0 && paths.every((path) => appliedPaths.has(path))) {
        markConflictSetApplied(conflictSet);
        advanceFromConflictSet(conflictSet);
      }
      return;
    }

    setIsSubmitting(true);
    setActionError(null);
    setPathErrors(new Map());
    try {
      const result = await bulkToggle.mutateAsync({
        gameId,
        paths: pendingPaths,
        enable: false,
      });
      const failures = new Map(
        result.failures.map((failure) => [failure.path, formatAppError(failure.error)]),
      );
      const confirmed = confirmedDisabledPaths(pendingPaths, result);
      setPathErrors(failures);
      setAppliedPaths((current) => new Set([...current, ...confirmed]));
      const complete = confirmed.length === pendingPaths.length && failures.size === 0;
      setRefreshRequired(true);
      if (complete) {
        markConflictSetApplied(conflictSet);
        advanceFromConflictSet(conflictSet);
      }
      let remaining: ConflictModSet[];
      try {
        remaining = await synchronizeConflicts();
      } catch (error) {
        setActionError(
          t('scanner:conflict_modal.refresh_failed', { error: formatAppError(error) }),
        );
        return;
      }
      const groupResolved = isConflictGroupResolved(conflictSet.modPaths, remaining);
      if (!complete && groupResolved) {
        markConflictSetApplied(conflictSet);
        advanceFromConflictSet(conflictSet);
      }
      if (!complete && failures.size === 0 && !groupResolved) {
        setActionError(t('scanner:conflict_modal.apply_incomplete'));
      }
    } catch (error) {
      setActionError(
        t('scanner:conflict_modal.submit_failed', {
          error: formatAppError(error),
        }),
      );
    } finally {
      setIsSubmitting(false);
    }
  };

  const handleKeep = (conflictSet: ConflictModSet, keepPath: string) => {
    if (isInteractionDisabled) return;
    const nextDecisions = chooseConflictModSetWinner(decisions, conflictSet, keepPath);
    const nextSummary = summarizeConflictResolution(conflictSet.conflicts, nextDecisions);
    setDecisions(nextDecisions);
    void applyDisabledPaths(conflictSet, nextSummary.disablePaths);
  };

  const handleDisable = () => {
    if (!activeConflictSet || summary.unresolvedCount > 0) return;
    void applyDisabledPaths(activeConflictSet, summary.disablePaths);
  };

  const selectGroups = (groups: ConflictModSet[], selected: boolean) => {
    setSelectedGroupKeys((current) => {
      const next = new Set(current);
      for (const group of groups) {
        if (selected) {
          next.add(group.key);
        } else {
          next.delete(group.key);
        }
      }
      return next;
    });
  };

  const selectedConflictSets = displayedConflictSets.filter((conflictSet) =>
    selectedGroupKeys.has(conflictSet.key),
  );

  return (
    <dialog
      ref={dialogRef}
      className="modal bg-overlay-mask"
      onCancel={(event) => {
        if (isBusy || hasPendingChoices) {
          event.preventDefault();
          if (!isBusy) handleClose();
        }
      }}
      onClose={handleClose}
    >
      <div className="modal-box flex h-[min(82dvh,52rem)] max-h-[calc(100dvh-1rem)] w-[calc(100%-1rem)] max-w-6xl flex-col rounded-lg border border-base-content/10 bg-base-100 p-0 shadow-none">
        <header className="flex shrink-0 items-start gap-3 border-b border-base-content/10 px-4 py-4 sm:px-6">
          <AlertTriangle className="mt-0.5 size-[18px] shrink-0 text-warning" aria-hidden="true" />
          <div className="min-w-0 flex-1 pr-2">
            <h3 className="text-base font-medium text-base-content">
              {t('scanner:conflict_modal.title')}
            </h3>
          </div>
          <button
            type="button"
            className="btn btn-sm btn-square min-h-11 min-w-11 btn-ghost focus-visible:outline focus-visible:outline-2 focus-visible:outline-warning focus-visible:outline-offset-2"
            onClick={handleClose}
            disabled={isBusy}
            aria-label={t('common:actions.close')}
          >
            <X size={18} />
          </button>
        </header>

        <div className="flex min-h-0 flex-1 flex-col overflow-hidden px-4 py-3 sm:px-6">
          {actionError && (
            <div className="alert alert-error mb-3 shrink-0 text-sm" role="alert">
              <span>{actionError}</span>
              {refreshRequired && (
                <button
                  type="button"
                  className="btn btn-sm btn-ghost"
                  disabled={isBusy}
                  onClick={() => void retryRefresh()}
                >
                  {t('scanner:conflict_modal.retry_ignored')}
                </button>
              )}
            </div>
          )}

          {Boolean(ignoredGroupsError) && (
            <div className="alert alert-warning mb-3 shrink-0 flex-wrap text-sm" role="alert">
              <span>
                {String(
                  t('scanner:conflict_modal.load_ignored_failed', {
                    error: formatAppError(ignoredGroupsError),
                  }),
                )}
              </span>
              {onRetryIgnoredGroups && (
                <button
                  type="button"
                  className="btn btn-sm min-h-11 btn-ghost"
                  onClick={onRetryIgnoredGroups}
                  disabled={isBusy}
                >
                  {t('scanner:conflict_modal.retry_ignored')}
                </button>
              )}
            </div>
          )}

          {conflicts.length === 0 && resolvedConflictSets.length === 0 ? (
            <p className="m-auto py-8 text-center text-success" role="status">
              {t('scanner:conflict_modal.empty')}
            </p>
          ) : (
            <div className="flex min-h-0 flex-1 flex-col">
              <div className="flex shrink-0 flex-col gap-3 border-b border-base-content/10 pb-3 sm:flex-row sm:items-center sm:justify-between">
                <div
                  className="flex flex-wrap gap-x-4"
                  role="tablist"
                  aria-label={t('scanner:conflict_modal.filter')}
                >
                  {(['unresolved', 'resolved', 'ignored'] as const).map((filterValue) => (
                    <button
                      key={filterValue}
                      type="button"
                      role="tab"
                      aria-selected={filter === filterValue}
                      className={`min-h-11 border-b-2 px-1 text-sm focus-visible:outline focus-visible:outline-2 focus-visible:outline-warning ${
                        filter === filterValue
                          ? 'border-warning font-semibold text-base-content'
                          : 'border-transparent text-base-content/65 hover:text-base-content'
                      }`}
                      onClick={() => {
                        setFilter(filterValue);
                        setSelectedGroupKeys(new Set());
                        setGroupSearch('');
                      }}
                      disabled={isInteractionDisabled}
                    >
                      {t(`scanner:conflict_modal.filter_${filterValue}`, {
                        count:
                          filterValue === 'unresolved'
                            ? unresolvedConflictSets.length
                            : filterValue === 'resolved'
                              ? resolvedConflictSets.length
                              : ignoredConflictSets.length,
                      })}
                    </button>
                  ))}
                </div>
                {isIgnoredGroupsLoading && (
                  <div
                    className="flex items-center gap-2 text-xs text-base-content/65"
                    role="status"
                  >
                    <span className="loading loading-spinner loading-xs" aria-hidden="true" />
                    {t('scanner:conflict_modal.loading_ignored')}
                  </div>
                )}
              </div>

              {displayedConflictSets.length === 0 ? (
                <p className="m-auto py-8 text-center text-sm text-base-content/65" role="status">
                  {t(`scanner:conflict_modal.empty_${filter}`)}
                </p>
              ) : (
                <div className="grid min-h-0 flex-1 grid-rows-[minmax(10rem,0.38fr)_minmax(0,1fr)] lg:grid-cols-[18rem_minmax(0,1fr)] lg:grid-rows-1">
                  <aside className="flex min-h-0 flex-col border-b border-base-content/10 lg:border-b-0 lg:border-r lg:pr-4">
                    <label className="relative mt-3 block shrink-0">
                      <Search
                        size={16}
                        className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-base-content/45"
                        aria-hidden="true"
                      />
                      <input
                        type="search"
                        value={groupSearch}
                        onChange={(event) => setGroupSearch(event.target.value)}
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
                            onChange={(event) =>
                              selectGroups(visibleConflictSets, event.target.checked)
                            }
                            disabled={isInteractionDisabled}
                            aria-label={t('scanner:conflict_modal.select_all')}
                          />
                          <span className="truncate">
                            {t('scanner:conflict_modal.select_all_short')}
                          </span>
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
                              onClick={() =>
                                void handleIgnoreGroups(
                                  selectedConflictSets,
                                  filter === 'unresolved',
                                )
                              }
                              disabled={isBusy}
                            >
                              {t(
                                `scanner:conflict_modal.${
                                  filter === 'unresolved'
                                    ? 'ignore_selected_short'
                                    : 'restore_selected_short'
                                }`,
                                { count: selectedConflictSets.length },
                              )}
                            </button>
                            <button
                              type="button"
                              className="btn btn-xs btn-ghost px-2"
                              onClick={() => setSelectedGroupKeys(new Set())}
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
                                    void handleIgnoreGroups(unresolvedConflictSets, true);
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
                        <p
                          className="px-3 py-6 text-center text-sm text-base-content/55"
                          role="status"
                        >
                          {t('scanner:conflict_modal.search_empty')}
                        </p>
                      ) : (
                        visibleConflictSets.map((group) => {
                          const isActive = group.key === activeConflictSet?.key;
                          const groupName = getConflictGroupName(group);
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
                                  onChange={(event) => selectGroups([group], event.target.checked)}
                                  disabled={isInteractionDisabled}
                                  aria-label={t('scanner:conflict_modal.select_named_group', {
                                    name: groupName,
                                  })}
                                />
                              )}
                              <button
                                type="button"
                                disabled={isInteractionDisabled}
                                onClick={() => setActiveKey(group.key)}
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

                  <section className="min-h-0 overflow-y-auto py-4 lg:pl-5" aria-live="polite">
                    {activeConflictSet && (
                      <ConflictGroupCard
                        key={activeConflictSet.key}
                        conflictSet={activeConflictSet}
                        decisions={decisions}
                        pathErrors={pathErrors}
                        disabled={isInteractionDisabled}
                        ignored={ignoredGroupKeys.has(activeConflictSet.key)}
                        applied={filter === 'resolved'}
                        onKeep={(path) => handleKeep(activeConflictSet, path)}
                        onDisable={(path) => {
                          setPathErrors(new Map());
                          setDecisions((current) => setModDecision(current, path, 'disable'));
                        }}
                        onOpenFolder={(path) => void handleOpenFolder(path)}
                        onIgnoreGroup={() => void handleIgnoreGroups([activeConflictSet], true)}
                        onRestoreGroup={() => void handleIgnoreGroups([activeConflictSet], false)}
                      />
                    )}
                  </section>
                </div>
              )}
            </div>
          )}
        </div>

        {conflicts.length > 0 && (
          <footer className="flex shrink-0 flex-wrap items-center gap-2 border-t border-base-content/10 px-4 py-4 sm:px-6">
            <div className="mr-auto text-xs text-base-content/65">
              {hasPendingChoices && (
                <>
                  <span>{t('scanner:conflict_modal.unsaved_choices')}</span>
                  <span className="mx-2 text-base-content/35" aria-hidden="true">
                    ·
                  </span>
                  <span>
                    {t('scanner:conflict_modal.disable_count_summary', {
                      count: pendingDisableCount,
                    })}
                  </span>
                </>
              )}
            </div>
            {filter === 'unresolved' && summary.disablePaths.length > 0 && (
              <button
                type="button"
                className="btn btn-sm min-h-11 btn-ghost"
                onClick={() => {
                  setDecisions(new Map());
                  setPathErrors(new Map());
                }}
                disabled={isInteractionDisabled}
              >
                {t('scanner:conflict_modal.clear_choices')}
              </button>
            )}
            <button
              type="button"
              className="btn btn-sm min-h-11 btn-ghost"
              onClick={handleClose}
              disabled={isBusy}
            >
              {t('common:actions.close')}
            </button>
            {filter === 'unresolved' && (
              <button
                type="button"
                className="btn btn-sm min-h-11 btn-warning"
                onClick={() => void handleDisable()}
                disabled={
                  isBusy ||
                  refreshRequired ||
                  filter !== 'unresolved' ||
                  summary.disablePaths.every((path) => appliedPaths.has(path)) ||
                  summary.unresolvedCount > 0
                }
              >
                {t('scanner:conflict_modal.apply_next')}
              </button>
            )}
          </footer>
        )}
      </div>
      <div className="modal-backdrop">
        <button
          type="button"
          onClick={handleClose}
          disabled={isBusy}
          aria-label={t('common:actions.close')}
        />
      </div>
    </dialog>
  );
}
