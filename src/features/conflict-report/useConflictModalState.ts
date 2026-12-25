import { useEffect, useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { ConflictInfo } from '@/entities/workspace';
import {
  useBulkToggle,
  useSetActiveModConflictGroupsIgnored,
} from '@/features/mod-runtime/@x/conflict-report';
import { formatWindowsPath } from '@/shared/lib/windowsPath';
import { commands } from '../../shared/api/tauri/bindings';
import { formatAppError } from '../../shared/lib/appError';
import { confirmedDisabledPaths, isConflictGroupResolved } from './conflictApplyResult';
import {
  chooseConflictModSetWinner,
  groupConflictsByModSet,
  setModDecision,
  summarizeConflictResolution,
  type ConflictDecisions,
  type ConflictModSet,
} from './conflictResolution';

export type ConflictFilter = 'unresolved' | 'resolved' | 'ignored';

export function getConflictModName(path: string): string {
  return path.split(/[\\/]/).pop() || path;
}

export function getConflictGroupName(group: ConflictModSet): string {
  return group.modPaths.map(getConflictModName).join(' / ');
}

function normalizeConflictPath(path: string): string {
  return formatWindowsPath(path)
    .replace(/[\\]+$/, '')
    .toLocaleLowerCase();
}

interface UseConflictModalStateParams {
  open: boolean;
  onClose: () => void;
  conflicts: ConflictInfo[];
  gameId: string;
  focusModPath: string | null;
  refreshConflicts?: () => Promise<ConflictInfo[]>;
  ignoredGroupKeys: ReadonlySet<string>;
}

export function useConflictModalState({
  open,
  onClose,
  conflicts,
  gameId,
  focusModPath,
  refreshConflicts,
  ignoredGroupKeys,
}: UseConflictModalStateParams) {
  const { t } = useTranslation(['scanner', 'common']);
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
  const sessionRef = useRef(0);
  const appliedFocusKeyRef = useRef<string | null>(null);

  useEffect(() => {
    sessionRef.current += 1;
  }, [gameId, open]);

  useEffect(() => {
    if (!open) return;
    const activeGroups = groupConflictsByModSet(conflicts);
    const currentKeys = new Set(activeGroups.map((group) => group.key));
    const reappearingPaths = new Set(activeGroups.flatMap((group) => group.modPaths));
    setAppliedKeys((current) => new Set([...current].filter((key) => !currentKeys.has(key))));
    setAppliedGroups((current) => current.filter((group) => !currentKeys.has(group.key)));
    setAppliedPaths(
      (current) => new Set([...current].filter((path) => !reappearingPaths.has(path))),
    );
  }, [conflicts, open]);

  const resetModalState = () => {
    setIsSubmitting(false);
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
  };

  useEffect(() => {
    if (open) return;
    resetModalState();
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

  useEffect(() => {
    if (!open) {
      appliedFocusKeyRef.current = null;
      return;
    }
    if (!focusModPath) return;

    const targetKey = normalizeConflictPath(focusModPath);
    if (appliedFocusKeyRef.current === targetKey) return;

    const unresolvedMatch = unresolvedConflictSets.find((group) =>
      group.modPaths.some((path) => normalizeConflictPath(path) === targetKey),
    );
    if (unresolvedMatch) {
      appliedFocusKeyRef.current = targetKey;
      setFilter('unresolved');
      setActiveKey(unresolvedMatch.key);
      return;
    }

    const ignoredMatch = ignoredConflictSets.find((group) =>
      group.modPaths.some((path) => normalizeConflictPath(path) === targetKey),
    );
    if (ignoredMatch) {
      appliedFocusKeyRef.current = targetKey;
      setFilter('ignored');
      setActiveKey(ignoredMatch.key);
    }
  }, [open, focusModPath, unresolvedConflictSets, ignoredConflictSets]);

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
    resetModalState();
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

    const session = sessionRef.current;
    setActionError(null);
    try {
      await ignoredGroupsMutation.mutateAsync({
        gameId,
        modPathGroups: groups.map((group) => group.modPaths),
        ignored,
      });
      if (sessionRef.current !== session) return;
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
      if (sessionRef.current !== session) return;
      setActionError(
        t('scanner:conflict_modal.ignore_failed', {
          error: formatAppError(error),
        }),
      );
    }
  };

  const synchronizeConflicts = async () => {
    const session = sessionRef.current;
    const latest = await (refreshConflicts
      ? refreshConflicts()
      : commands.getActiveModConflicts(gameId));
    const remaining = groupConflictsByModSet(latest);
    if (sessionRef.current !== session) return remaining;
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

    const session = sessionRef.current;
    setIsSubmitting(true);
    setActionError(null);
    setPathErrors(new Map());
    try {
      const result = await bulkToggle.mutateAsync({
        gameId,
        paths: pendingPaths,
        enable: false,
      });
      if (sessionRef.current !== session) return;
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
        if (sessionRef.current !== session) return;
      } catch (error) {
        if (sessionRef.current !== session) return;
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
      if (sessionRef.current !== session) return;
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
    if (isInteractionDisabled || !activeConflictSet || summary.unresolvedCount > 0) return;
    void applyDisabledPaths(activeConflictSet, summary.disablePaths);
  };

  const handleSelectDisable = (path: string) => {
    setPathErrors(new Map());
    setDecisions((current) => setModDecision(current, path, 'disable'));
  };

  const handleClearChoices = () => {
    setDecisions(new Map());
    setPathErrors(new Map());
  };

  const handleSelectFilter = (filterValue: ConflictFilter) => {
    setFilter(filterValue);
    setSelectedGroupKeys(new Set());
    setGroupSearch('');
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

  return {
    decisions,
    appliedPaths,
    refreshRequired,
    pathErrors,
    actionError,
    filter,
    selectedGroupKeys,
    groupSearch,
    setGroupSearch,
    setActiveKey,
    setSelectedGroupKeys,
    unresolvedConflictSets,
    ignoredConflictSets,
    resolvedConflictSets,
    displayedConflictSets,
    visibleConflictSets,
    selectedConflictSets,
    activeConflictSet,
    summary,
    isBusy,
    isInteractionDisabled,
    hasPendingChoices,
    pendingDisableCount,
    allDisplayedSelected,
    handleClose,
    handleOpenFolder,
    handleIgnoreGroups,
    retryRefresh,
    applyDisabledPaths,
    handleKeep,
    handleDisable,
    handleSelectDisable,
    handleClearChoices,
    handleSelectFilter,
    selectGroups,
  };
}
