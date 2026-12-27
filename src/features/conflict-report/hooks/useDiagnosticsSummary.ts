import { useQuery } from '@tanstack/react-query';
import { useCallback, useEffect, useMemo, useState } from 'react';
import { useAppStore } from '@/app/store';
import {
  useActiveConflicts,
  useIgnoredActiveModConflictGroupKeys,
} from '@/features/mod-runtime/@x/conflict-report';
import { commands } from '@/shared/api/tauri/bindings';
import { buildConflictModSetKey } from '../conflictResolution';
import { BROKEN_FILE_ISSUE_CODES, buildIniIssueKey } from '../utils/diagnosticsShared';
import { useWorkspaceModDiagnosticsQuery } from './useWorkspaceModDiagnosticsQuery';

import {
  buildIgnoredItemKey,
  DIAGNOSTICS_IGNORED_EVENT,
  readIgnoredCategories,
  readIgnoredItems,
  toggleIgnoredCategory as persistToggleIgnoredCategory,
  toggleIgnoredItem as persistToggleIgnoredItem,
  type IgnorableCategoryId,
  type IgnorableItemScope,
} from '@/shared/lib/diagnosticsIgnore';

export type { IgnorableCategoryId, IgnorableItemScope };

function extractFolderFromIssue(filePath: string | null | undefined, code: string): string {
  const raw = (filePath ?? '').replace(/\\/g, '/').replace(/\/+$/, '');
  if (!raw) return '(unknown)';
  if (code === 'missing_mod_ini') return raw;
  const idx = raw.lastIndexOf('/');
  return idx > 0 ? raw.slice(0, idx) : raw;
}

interface UseDiagnosticsSummaryOptions {
  /** When false, runtime/heavy queries only read cache until explicitly refetched. */
  autoFetchRuntime?: boolean;
  autoFetchHeavy?: boolean;
  autoFetchConflicts?: boolean;
}

/** Single source of truth for Dashboard and Diagnostics health counts. */
export function useDiagnosticsSummary(
  gameId: string | null,
  options: UseDiagnosticsSummaryOptions = {},
) {
  const { autoFetchRuntime = false, autoFetchHeavy = false, autoFetchConflicts = true } = options;
  const [ignoredCategories, setIgnoredCategories] = useState<Set<IgnorableCategoryId>>(() =>
    readIgnoredCategories(gameId),
  );
  const [ignoredItems, setIgnoredItems] = useState<Set<string>>(() => readIgnoredItems(gameId));

  useEffect(() => {
    setIgnoredCategories(readIgnoredCategories(gameId));
    setIgnoredItems(readIgnoredItems(gameId));
  }, [gameId]);

  useEffect(() => {
    if (!gameId || typeof window === 'undefined') return;
    const onChanged = (event: Event) => {
      const detail = (event as CustomEvent<{ gameId?: string }>).detail;
      if (!detail?.gameId || detail.gameId === gameId) {
        setIgnoredCategories(readIgnoredCategories(gameId));
        setIgnoredItems(readIgnoredItems(gameId));
      }
    };
    window.addEventListener(DIAGNOSTICS_IGNORED_EVENT, onChanged);
    return () => window.removeEventListener(DIAGNOSTICS_IGNORED_EVENT, onChanged);
  }, [gameId]);

  const toggleIgnoreCategory = useCallback(
    (category: IgnorableCategoryId) => {
      if (!gameId) return;
      persistToggleIgnoredCategory(gameId, category);
      setIgnoredCategories(readIgnoredCategories(gameId));
    },
    [gameId],
  );

  const toggleIgnoreItem = useCallback(
    (scope: IgnorableItemScope, itemId: string) => {
      if (!gameId) return;
      persistToggleIgnoredItem(gameId, scope, itemId);
      setIgnoredItems(readIgnoredItems(gameId));
    },
    [gameId],
  );

  const isIgnored = useCallback(
    (category: IgnorableCategoryId) => ignoredCategories.has(category),
    [ignoredCategories],
  );

  const isItemIgnored = useCallback(
    (scope: IgnorableItemScope, itemId: string) =>
      ignoredItems.has(buildIgnoredItemKey(scope, itemId)),
    [ignoredItems],
  );

  const diagnosticsQuery = useWorkspaceModDiagnosticsQuery(gameId);
  const runtimeQuery = useQuery({
    queryKey: ['runtimeLibraryStatus', gameId],
    queryFn: () => commands.getRuntimeLibraryStatus(gameId!),
    enabled: Boolean(gameId) && autoFetchRuntime,
    staleTime: 30_000,
  });
  const heavyModsQuery = useQuery({
    queryKey: ['heavyModsDiagnostics', gameId],
    queryFn: () => commands.auditGameHeavyMods(gameId!),
    enabled: Boolean(gameId) && autoFetchHeavy,
    staleTime: 60_000,
  });
  const activeConflicts = useActiveConflicts({ enabled: autoFetchConflicts });
  const ignoredGroupsQuery = useIgnoredActiveModConflictGroupKeys({
    enabled: autoFetchConflicts,
  });
  const folderConflictCount = useAppStore((state) =>
    gameId
      ? (state.folderConflictReportsByGame[gameId]?.groups.length ??
        state.folderConflictsByGame[gameId]?.length ??
        0)
      : 0,
  );

  const ignoredGroupKeys = useMemo(
    () => new Set(ignoredGroupsQuery.data ?? []),
    [ignoredGroupsQuery.data],
  );
  const visibleHashConflicts = useMemo(
    () =>
      (activeConflicts.data ?? []).filter(
        (conflict) => !ignoredGroupKeys.has(buildConflictModSetKey(conflict.mod_paths)),
      ),
    [activeConflicts.data, ignoredGroupKeys],
  );
  const hashConflictCount = visibleHashConflicts.length;
  const definiteHashConflictCount = useMemo(
    () => visibleHashConflicts.filter((conflict) => conflict.certainty === 'definite').length,
    [visibleHashConflicts],
  );
  const potentialHashConflictCount = hashConflictCount - definiteHashConflictCount;

  const libConflictCount = useMemo(() => {
    const libs = runtimeQuery.data?.libraries ?? [];
    const dupCount = libs.filter(
      (l) => (l.shadowed_in_mods || l.duplicate_in_mods) && !isItemIgnored('libraries', l.id),
    ).length;
    return dupCount + (runtimeQuery.data?.debugger_active ? 1 : 0);
  }, [runtimeQuery.data, isItemIgnored]);
  const installedLibCount = useMemo(
    () => (runtimeQuery.data?.libraries ?? []).filter((l) => l.source !== 'missing').length,
    [runtimeQuery.data?.libraries],
  );

  const hasStructuredDupLibs = useMemo(
    () =>
      (runtimeQuery.data?.libraries ?? []).some((l) => l.shadowed_in_mods || l.duplicate_in_mods),
    [runtimeQuery.data],
  );

  const allFilteredIssues = useMemo(() => {
    const issues = diagnosticsQuery.data?.issues ?? [];
    return issues.filter(
      (i) => !(i.code === 'duplicate_library_namespace' && hasStructuredDupLibs),
    );
  }, [diagnosticsQuery.data?.issues, hasStructuredDupLibs]);

  const brokenFileIssues = useMemo(
    () =>
      allFilteredIssues.filter((i) => {
        if (!BROKEN_FILE_ISSUE_CODES.has(i.code)) return false;
        const folder = extractFolderFromIssue(i.file_path, i.code);
        return !isItemIgnored('broken_files', folder);
      }),
    [allFilteredIssues, isItemIgnored],
  );
  const brokenFileErrorCount = useMemo(
    () => brokenFileIssues.filter((i) => i.severity === 'error').length,
    [brokenFileIssues],
  );
  const brokenFilePotentialCount = brokenFileIssues.length - brokenFileErrorCount;

  const iniAuditIssues = useMemo(
    () =>
      allFilteredIssues.filter((i) => {
        if (BROKEN_FILE_ISSUE_CODES.has(i.code)) return false;
        const itemKey = buildIniIssueKey(i);
        return !isItemIgnored('ini_audit', itemKey);
      }),
    [allFilteredIssues, isItemIgnored],
  );
  const iniErrorCount = useMemo(
    () => iniAuditIssues.filter((i) => i.severity === 'error').length,
    [iniAuditIssues],
  );
  const iniPotentialCount = iniAuditIssues.length - iniErrorCount;

  const heavyModsTotal = useMemo(() => {
    const mods = heavyModsQuery.data?.heavy_mods ?? [];
    if (mods.length === 0) {
      return (heavyModsQuery.data?.heavy_count ?? 0) + (heavyModsQuery.data?.overkill_count ?? 0);
    }
    return mods.filter((mod) => !isItemIgnored('heavy_mods', mod.relative_path)).length;
  }, [heavyModsQuery.data, isItemIgnored]);

  const totalErrors =
    (isIgnored('libraries') ? 0 : libConflictCount) +
    (diagnosticsQuery.data
      ? (isIgnored('broken_files') ? 0 : brokenFileErrorCount) +
        (isIgnored('ini_audit') ? 0 : iniErrorCount)
      : 0) +
    (isIgnored('hash_conflicts') ? 0 : definiteHashConflictCount) +
    (isIgnored('folder_conflicts') ? 0 : folderConflictCount);

  const totalPotential =
    (diagnosticsQuery.data
      ? (isIgnored('broken_files') ? 0 : brokenFilePotentialCount) +
        (isIgnored('ini_audit') ? 0 : iniPotentialCount)
      : 0) +
    (isIgnored('heavy_mods') ? 0 : heavyModsTotal) +
    (isIgnored('hash_conflicts') ? 0 : potentialHashConflictCount);

  const totalAttention = totalErrors + totalPotential;

  return {
    diagnosticsQuery,
    runtimeQuery,
    heavyModsQuery,
    activeConflicts,
    folderConflictCount,
    hashConflictCount,
    libConflictCount,
    installedLibCount,
    brokenFileIssues,
    brokenFileErrorCount,
    brokenFilePotentialCount,
    iniAuditIssues,
    iniErrorCount,
    iniPotentialCount,
    heavyModsTotal,
    totalErrors,
    totalPotential,
    totalAttention,
    ignoredCategories,
    ignoredItems,
    isIgnored,
    isItemIgnored,
    toggleIgnoreCategory,
    toggleIgnoreItem,
  };
}
