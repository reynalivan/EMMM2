'use no memo';

import {
  AlertTriangle,
  ChevronRight,
  ExternalLink,
  Eye,
  EyeOff,
  FolderOpen,
  PowerOff,
  RefreshCw,
  ShieldCheck,
} from 'lucide-react';
import { type UseQueryResult, useQuery, useQueryClient } from '@tanstack/react-query';
import { useVirtualizer } from '@tanstack/react-virtual';
import { useEffect, useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { resolveModHealthIssueTranslationCode } from '@/entities/mod';
import { useBulkToggle } from '@/features/mod-runtime/@x/conflict-report';
import {
  commands,
  type CoreLibraryStatusDto,
  type GameModDiagnosticsReport,
  type IniRepairPreviewDto,
  type ModHealthIssue,
  type NamespaceRenamePreviewDto,
} from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { buildIgnoredItemKey } from '@/shared/lib/diagnosticsIgnore';
import { publishQueryInvalidations } from '@/shared/lib/queryRefresh';
import { useToastStore } from '@/shared/ui/toast';
import { useDiagnosticsIgnored } from '../hooks/useDiagnosticsIgnored';
import { useWorkspaceModDiagnosticsQuery } from '../hooks/useWorkspaceModDiagnosticsQuery';
import {
  BROKEN_FILE_ISSUE_CODES,
  buildIniIssueKey,
  joinModsPath,
  measureVirtualRow,
} from '../utils/diagnosticsShared';
import { IniQuickFixPreview } from './IniQuickFixPreview';
import { LibraryCopyList } from './LibraryCopyList';

type BrokenFilter = 'all' | 'corrupt' | 'missing' | 'ini';
type IniAuditFilter = 'all' | 'namespace' | 'duplicate_lib' | 'missing_lib' | 'syntax';

interface WorkspaceModDiagnosticsPanelProps {
  gameId: string | null;
  modsRoot?: string | null;
  query?: UseQueryResult<GameModDiagnosticsReport>;
  issueCategory?: 'all' | 'broken_files' | 'ini_audit';
  onOpenLibraries?: () => void;
}

const REPAIRABLE_ISSUE_CODES = new Set([
  'condition_unbalanced',
  'condition_order',
  'ini_syntax_error',
]);
const DIAGNOSTICS_VIRTUALIZE_THRESHOLD = 25;

function extractMissingLibName(message: string): string {
  const match = message.match(/^References\s+(.+?)\s+helper library/i);
  return match?.[1]?.trim() || message;
}

function extractModFolder(issue: ModHealthIssue): string {
  const raw = (issue.file_path ?? '').replace(/\\/g, '/').replace(/\/+$/, '');
  if (!raw) return '(unknown)';
  if (issue.code === 'missing_mod_ini') return raw;
  const idx = raw.lastIndexOf('/');
  return idx > 0 ? raw.slice(0, idx) : raw;
}

function extractFolderName(relFolder: string): string {
  const idx = relFolder.lastIndexOf('/');
  return idx >= 0 ? relFolder.slice(idx + 1) : relFolder;
}

function classifyBrokenCode(code: string): Exclude<BrokenFilter, 'all'> {
  if (code === 'asset_corrupt' || code === 'ini_empty') return 'corrupt';
  if (code === 'resource_missing' || code === 'missing_mod_ini') return 'missing';
  return 'ini';
}

function summarizeBrokenGroup(items: ModHealthIssue[]): string {
  let corrupt = 0;
  let missing = 0;
  let ini = 0;
  for (const item of items) {
    const kind = classifyBrokenCode(item.code);
    if (kind === 'corrupt') corrupt += 1;
    else if (kind === 'missing') missing += 1;
    else ini += 1;
  }
  const parts: string[] = [];
  if (corrupt > 0) parts.push(`${corrupt} corrupt / empty`);
  if (missing > 0) parts.push(`${missing} missing file${missing > 1 ? 's' : ''}`);
  if (ini > 0) parts.push(`${ini} unreadable INI`);
  return parts.join(', ');
}

export function WorkspaceModDiagnosticsPanel({
  gameId,
  modsRoot,
  query: externalQuery,
  issueCategory = 'all',
  onOpenLibraries,
}: WorkspaceModDiagnosticsPanelProps) {
  const { t } = useTranslation(['settings', 'preview']);
  const queryClient = useQueryClient();
  const addToast = useToastStore((state) => state.addToast);
  const bulkToggle = useBulkToggle();
  const [busyPaths, setBusyPaths] = useState<Set<string>>(() => new Set());
  const [brokenFilter, setBrokenFilter] = useState<BrokenFilter>('all');
  const [iniFilter, setIniFilter] = useState<IniAuditFilter>('all');
  const [expandedFolders, setExpandedFolders] = useState<Set<string>>(() => new Set());
  const [showIgnored, setShowIgnored] = useState(false);
  const { ignoredItems, toggleIgnored } = useDiagnosticsIgnored(gameId);
  const [brokenScrollEl, setBrokenScrollEl] = useState<HTMLDivElement | null>(null);
  const [otherScrollEl, setOtherScrollEl] = useState<HTMLDivElement | null>(null);
  const [renamePreview, setRenamePreview] = useState<{
    filePath: string;
    data: NamespaceRenamePreviewDto;
  } | null>(null);
  const [repairPreview, setRepairPreview] = useState<{
    filePath: string;
    data: IniRepairPreviewDto;
  } | null>(null);
  const gameIdRef = useRef(gameId);
  useEffect(() => {
    gameIdRef.current = gameId;
    setBusyPaths(new Set());
    setBrokenFilter('all');
    setIniFilter('all');
    setExpandedFolders(new Set());
    setRenamePreview(null);
    setRepairPreview(null);
  }, [gameId]);

  const internalQuery = useWorkspaceModDiagnosticsQuery(gameId);
  const auditQuery = externalQuery ?? internalQuery;
  const runtimeQuery = useQuery({
    queryKey: ['runtimeLibraryStatus', gameId],
    queryFn: () => commands.getRuntimeLibraryStatus(gameId!),
    enabled: Boolean(gameId),
    staleTime: 30_000,
  });
  const report = auditQuery.data;

  const grouped = useMemo(() => {
    const rawIssues = report?.issues ?? [];
    const issues =
      issueCategory === 'broken_files'
        ? rawIssues.filter((i) => BROKEN_FILE_ISSUE_CODES.has(i.code))
        : issueCategory === 'ini_audit'
          ? rawIssues.filter((i) => !BROKEN_FILE_ISSUE_CODES.has(i.code))
          : rawIssues;
    const includeLibs = issueCategory !== 'broken_files';
    const dupLibs: CoreLibraryStatusDto[] = includeLibs
      ? (runtimeQuery.data?.libraries ?? []).filter(
          (lib) => lib.shadowed_in_mods || lib.duplicate_in_mods,
        )
      : [];
    const libsById = new Map<string, CoreLibraryStatusDto>(
      (runtimeQuery.data?.libraries ?? []).map((lib) => [lib.id, lib]),
    );
    const hasStructuredDupLibs = dupLibs.length > 0;
    const missingByLib = new Map<string, { libName: string; items: ModHealthIssue[] }>();
    const otherIssues: ModHealthIssue[] = [];

    for (const issue of issues) {
      if (issue.code === 'duplicate_library_namespace' && hasStructuredDupLibs) {
        continue;
      }
      if (includeLibs && issue.code === 'missing_library_dependency') {
        const key = issue.library_id || extractMissingLibName(issue.message);
        const displayName =
          (issue.library_id ? libsById.get(issue.library_id)?.display_name : undefined) ??
          extractMissingLibName(issue.message);
        const existing = missingByLib.get(key) ?? { libName: displayName, items: [] };
        existing.items.push(issue);
        missingByLib.set(key, existing);
        continue;
      }
      otherIssues.push(issue);
    }

    const missingGroups = Array.from(missingByLib.entries()).map(([key, value]) => ({
      key,
      libName: value.libName,
      items: value.items,
    }));

    const brokenModGroups =
      issueCategory === 'broken_files'
        ? Array.from(
            otherIssues.reduce((map, item) => {
              const folder = extractModFolder(item);
              const existing = map.get(folder) ?? [];
              existing.push(item);
              map.set(folder, existing);
              return map;
            }, new Map<string, ModHealthIssue[]>()),
          )
            .map(([folder, items]) => ({
              folder,
              items,
              hasError: items.some((i) => i.severity === 'error'),
              ignored: ignoredItems.has(buildIgnoredItemKey('broken_files', folder)),
            }))
            .sort(
              (a, b) => Number(a.ignored) - Number(b.ignored) || b.items.length - a.items.length,
            )
        : [];

    const activeBrokenCount = brokenModGroups
      .filter((g) => !g.ignored)
      .reduce((sum, g) => sum + g.items.length, 0);
    const ignoredBrokenCount = brokenModGroups.filter((g) => g.ignored).length;

    const annotatedOtherIssues = otherIssues.map((issue) => {
      const key = buildIniIssueKey(issue);
      return {
        issue,
        key,
        ignored: ignoredItems.has(buildIgnoredItemKey('ini_audit', key)),
      };
    });

    const activeIniCount =
      dupLibs.length +
      missingGroups.length +
      annotatedOtherIssues.filter((entry) => !entry.ignored).length;
    const ignoredIniCount = annotatedOtherIssues.filter((entry) => entry.ignored).length;

    const totalCount = issueCategory === 'broken_files' ? activeBrokenCount : activeIniCount;

    return {
      dupLibs,
      libsById,
      missingGroups,
      otherIssues: annotatedOtherIssues,
      brokenModGroups,
      totalCount,
      ignoredCount: issueCategory === 'broken_files' ? ignoredBrokenCount : ignoredIniCount,
    };
  }, [issueCategory, report?.issues, runtimeQuery.data?.libraries, ignoredItems]);

  const brokenCounts = useMemo(() => {
    let corrupt = 0;
    let missing = 0;
    let ini = 0;
    for (const group of grouped.brokenModGroups) {
      if (group.ignored && !showIgnored) continue;
      if (group.items.some((i) => classifyBrokenCode(i.code) === 'corrupt')) corrupt += 1;
      if (group.items.some((i) => classifyBrokenCode(i.code) === 'missing')) missing += 1;
      if (group.items.some((i) => classifyBrokenCode(i.code) === 'ini')) ini += 1;
    }
    const visibleTotal = grouped.brokenModGroups.filter((g) => showIgnored || !g.ignored).length;
    return { all: visibleTotal, corrupt, missing, ini };
  }, [grouped.brokenModGroups, showIgnored]);

  const visibleBrokenGroups = useMemo(() => {
    return grouped.brokenModGroups.filter((group) => {
      if (!showIgnored && group.ignored) return false;
      if (brokenFilter === 'all') return true;
      return group.items.some((i) => classifyBrokenCode(i.code) === brokenFilter);
    });
  }, [grouped.brokenModGroups, showIgnored, brokenFilter]);

  const iniCounts = useMemo(() => {
    const visibleOther = grouped.otherIssues.filter((entry) => showIgnored || !entry.ignored);
    return {
      all: grouped.dupLibs.length + grouped.missingGroups.length + visibleOther.length,
      namespace: visibleOther.filter(
        ({ issue }) =>
          issue.code === 'duplicate_mod_namespace' ||
          issue.code === 'core_importer_namespace_shadow',
      ).length,
      duplicate_lib: grouped.dupLibs.length,
      missing_lib: grouped.missingGroups.length,
      syntax: visibleOther.filter(({ issue }) => REPAIRABLE_ISSUE_CODES.has(issue.code)).length,
    };
  }, [grouped.dupLibs.length, grouped.missingGroups.length, grouped.otherIssues, showIgnored]);

  const visibleDupLibs =
    iniFilter === 'all' || iniFilter === 'duplicate_lib' ? grouped.dupLibs : [];
  const visibleMissingGroups =
    iniFilter === 'all' || iniFilter === 'missing_lib' ? grouped.missingGroups : [];
  const visibleOtherIssues = grouped.otherIssues.filter(({ issue, ignored }) => {
    if (!showIgnored && ignored) return false;
    if (iniFilter === 'all') return true;
    if (iniFilter === 'namespace') {
      return (
        issue.code === 'duplicate_mod_namespace' || issue.code === 'core_importer_namespace_shadow'
      );
    }
    if (iniFilter === 'syntax') return REPAIRABLE_ISSUE_CODES.has(issue.code);
    return false;
  });

  const shouldVirtualizeBroken =
    issueCategory === 'broken_files' &&
    visibleBrokenGroups.length > DIAGNOSTICS_VIRTUALIZE_THRESHOLD;
  const shouldVirtualizeOther =
    issueCategory !== 'broken_files' &&
    visibleOtherIssues.length > DIAGNOSTICS_VIRTUALIZE_THRESHOLD;

  // TanStack Virtual exposes imperative methods that React Compiler cannot safely memoize.
  // eslint-disable-next-line react-hooks/incompatible-library
  const brokenVirtualizer = useVirtualizer({
    count: issueCategory === 'broken_files' ? visibleBrokenGroups.length : 0,
    enabled: shouldVirtualizeBroken,
    getScrollElement: () => brokenScrollEl,
    estimateSize: () => 60,
    measureElement: measureVirtualRow,
    overscan: 8,
    initialRect: { width: 0, height: 1_000 },
  });

  const otherVirtualizer = useVirtualizer({
    count: issueCategory !== 'broken_files' ? visibleOtherIssues.length : 0,
    enabled: shouldVirtualizeOther,
    getScrollElement: () => otherScrollEl,
    estimateSize: () => 68,
    measureElement: measureVirtualRow,
    overscan: 8,
    initialRect: { width: 0, height: 1_000 },
  });

  const refreshAfterFix = async (targetGameId: string | null = gameId) => {
    const tasks: Promise<unknown>[] = [
      publishQueryInvalidations(queryClient, [['runtimeLibraryStatus', targetGameId]], 'active'),
    ];
    if (gameIdRef.current === targetGameId) {
      tasks.push(auditQuery.refetch());
    }
    await Promise.all(tasks);
  };

  const toggleExpandFolder = (folder: string) => {
    setExpandedFolders((prev) => {
      const next = new Set(prev);
      if (next.has(folder)) next.delete(folder);
      else next.add(folder);
      return next;
    });
  };

  const handleToggleIgnore = (scope: 'broken_files' | 'ini_audit', itemId: string) => {
    toggleIgnored(scope, itemId);
  };

  const runDiagnosticAction = async (
    key: string | null,
    task: (targetGameId: string | null) => Promise<void>,
    refresh = false,
  ) => {
    const targetGameId = gameId;
    if (key !== null) {
      setBusyPaths((prev) => {
        const next = new Set(prev);
        next.add(key);
        return next;
      });
    }
    try {
      await task(targetGameId);
      if (refresh) await refreshAfterFix(targetGameId);
    } catch (error) {
      if (gameIdRef.current === targetGameId) {
        addToast('error', formatAppError(error));
      }
    } finally {
      if (key !== null && gameIdRef.current === targetGameId) {
        setBusyPaths((prev) => {
          if (!prev.has(key)) return prev;
          const next = new Set(prev);
          next.delete(key);
          return next;
        });
      }
    }
  };

  const handleOpenModFolder = (relFolder: string) => {
    if (!gameId || !modsRoot) return;
    void runDiagnosticAction(null, async () => {
      await commands.openInExplorer(gameId, joinModsPath(modsRoot, relFolder));
    });
  };

  const handleDisableModFolder = (relFolder: string) => {
    if (!gameId || !modsRoot) return;
    const absPath = joinModsPath(modsRoot, relFolder);
    return runDiagnosticAction(
      `disable:${relFolder}`,
      async () => {
        await bulkToggle.mutateAsync({ gameId, paths: [absPath], enable: false });
        addToast(
          'success',
          t('settings:maintenance.mod_diagnostics.mod_disabled', { folder: relFolder }),
        );
      },
      true,
    );
  };

  const handleQuarantineCopy = (relativePath: string) => {
    if (!gameId) return;
    return runDiagnosticAction(
      relativePath,
      async () => {
        const result = await commands.resolveShadowingLibrary(gameId, relativePath);
        addToast(
          'success',
          t('settings:maintenance.runtime_libraries.quarantined', {
            path: result.disabled_path,
          }),
        );
      },
      true,
    );
  };

  const handleMoveBundledLibrary = (relativePath: string) => {
    if (!gameId) return;
    return runDiagnosticAction(
      `move:${relativePath}`,
      async () => {
        const result = await commands.moveBundledLibraryToBufferValues(gameId, relativePath);
        addToast(
          'success',
          t('settings:maintenance.mod_diagnostics.moved_to_buffer_values', {
            files: result.moved_files.join(', '),
          }),
        );
      },
      true,
    );
  };

  const handleOpenIssueIni = (relativePath: string) => {
    if (!gameId || !modsRoot) return;
    void runDiagnosticAction(null, async () => {
      await commands.openIniInEditor(gameId, modsRoot, relativePath);
    });
  };

  const handlePreviewRename = (relativePath: string) => {
    if (!gameId) return;
    return runDiagnosticAction(`rename:${relativePath}`, async (targetGameId) => {
      if (!targetGameId) return;
      const data = await commands.previewRenameModNamespace(targetGameId, relativePath, null);
      if (gameIdRef.current !== targetGameId) return;
      setRepairPreview(null);
      setRenamePreview({ filePath: relativePath, data });
    });
  };

  const handleApplyRename = () => {
    if (!gameId || !renamePreview) return;
    return runDiagnosticAction(
      `apply-rename:${renamePreview.filePath}`,
      async () => {
        const result = await commands.applyRenameModNamespace(
          gameId,
          renamePreview.filePath,
          renamePreview.data.new_namespace,
        );
        addToast(
          'success',
          t('settings:maintenance.mod_diagnostics.rename_namespace_done', {
            old: result.old_namespace,
            new: result.new_namespace,
            count: result.modified_files.length,
          }),
        );
        setRenamePreview(null);
      },
      true,
    );
  };

  const handlePreviewRepair = (relativePath: string) => {
    if (!gameId) return;
    return runDiagnosticAction(`repair:${relativePath}`, async (targetGameId) => {
      if (!targetGameId) return;
      const data = await commands.previewSafeIniRepair(targetGameId, relativePath);
      if (gameIdRef.current !== targetGameId) return;
      if (data.fix_count === 0 && !data.has_backup) {
        addToast('info', t('settings:maintenance.mod_diagnostics.repair_ini_none'));
        return;
      }
      setRenamePreview(null);
      setRepairPreview({ filePath: relativePath, data });
    });
  };

  const handleApplyRepair = () => {
    if (!gameId || !repairPreview) return;
    return runDiagnosticAction(
      `apply-repair:${repairPreview.filePath}`,
      async () => {
        const result = await commands.applySafeIniRepair(gameId, repairPreview.filePath);
        addToast(
          'success',
          t('settings:maintenance.mod_diagnostics.repair_ini_done', {
            path: result.relative_path,
            count: result.fix_count,
          }),
        );
        setRepairPreview(null);
      },
      true,
    );
  };

  const handleRestoreRepair = () => {
    if (!gameId || !repairPreview) return;
    return runDiagnosticAction(
      `restore-repair:${repairPreview.filePath}`,
      async () => {
        const restored = await commands.restoreSafeIniRepair(gameId, repairPreview.filePath);
        addToast(
          'success',
          t('settings:maintenance.mod_diagnostics.restore_backup_done', { path: restored }),
        );
        setRepairPreview(null);
      },
      true,
    );
  };

  const renderBrokenGroupRow = (
    group: (typeof visibleBrokenGroups)[number],
    virtual?: { index: number; start: number },
  ) => {
    const { folder, items, hasError, ignored } = group;
    const isCore = folder.startsWith('Core/');
    const canActOnFolder = Boolean(modsRoot) && folder !== '(unknown)' && !isCore;
    const expanded = expandedFolders.has(folder);
    return (
      <li
        key={`broken:${folder}`}
        data-index={virtual?.index}
        ref={virtual ? brokenVirtualizer.measureElement : undefined}
        style={virtual ? { transform: `translateY(${virtual.start}px)` } : undefined}
        className={`${
          virtual
            ? 'absolute left-0 top-0 w-full border-b border-base-content/10 last:border-b-0 '
            : ''
        }px-3 py-2.5 ${ignored ? 'opacity-65' : ''}`}
      >
        <div className="flex items-start justify-between gap-2">
          <button
            type="button"
            className="flex min-w-0 flex-1 items-start gap-2 text-left"
            onClick={() => toggleExpandFolder(folder)}
            aria-expanded={expanded}
          >
            <ChevronRight
              size={14}
              aria-hidden="true"
              className={`mt-0.5 shrink-0 text-base-content/50 transition-transform ${
                expanded ? 'rotate-90' : ''
              }`}
            />
            <div className="min-w-0 flex-1 space-y-0.5">
              <div className="flex flex-wrap items-center gap-1.5">
                <span
                  className={`h-1.5 w-1.5 shrink-0 rounded-full ${
                    ignored ? 'bg-success' : hasError ? 'bg-error' : 'bg-warning'
                  }`}
                  aria-hidden="true"
                />
                <span className="truncate font-semibold text-base-content">
                  {extractFolderName(folder)}
                </span>
                {ignored && (
                  <span className="badge badge-success badge-soft badge-xs">
                    {t('settings:diagnostics.status.ignored')}
                  </span>
                )}
              </div>
              <p className="text-[11px] text-base-content/70">{summarizeBrokenGroup(items)}</p>
            </div>
          </button>

          <div className="flex shrink-0 items-center gap-1">
            {canActOnFolder && (
              <>
                <button
                  type="button"
                  className="btn btn-outline btn-xs"
                  disabled={busyPaths.has(`disable:${folder}`) || bulkToggle.isPending}
                  onClick={() => void handleDisableModFolder(folder)}
                >
                  <PowerOff size={12} aria-hidden="true" />
                  <span className="hidden sm:inline">
                    {t('settings:maintenance.mod_diagnostics.disable_mod')}
                  </span>
                </button>
                <button
                  type="button"
                  className="btn btn-ghost btn-xs btn-square"
                  title={t('settings:maintenance.mod_diagnostics.open_folder')}
                  aria-label={t('settings:maintenance.mod_diagnostics.open_folder')}
                  onClick={() => void handleOpenModFolder(folder)}
                >
                  <FolderOpen size={13} aria-hidden="true" />
                </button>
              </>
            )}
            <button
              type="button"
              className="btn btn-ghost btn-xs btn-square text-base-content/60"
              title={ignored ? t('settings:diagnostics.actions.unignore') : 'Ignore mod'}
              aria-label={ignored ? t('settings:diagnostics.actions.unignore') : 'Ignore mod'}
              onClick={() => handleToggleIgnore('broken_files', folder)}
            >
              {ignored ? (
                <Eye size={13} aria-hidden="true" />
              ) : (
                <EyeOff size={13} aria-hidden="true" />
              )}
            </button>
          </div>
        </div>

        {expanded && (
          <ul className="ml-1.5 mt-2 space-y-1.5 border-l border-base-content/15 pl-4">
            {items.map((item, idx) => {
              const codeKey = resolveModHealthIssueTranslationCode(item.code);
              const canOpenIni =
                Boolean(modsRoot) && Boolean(item.file_path?.toLowerCase().endsWith('.ini'));
              return (
                <li
                  key={`${item.code}:${item.file_path ?? ''}:${item.line ?? idx}`}
                  className="flex flex-wrap items-start justify-between gap-2 rounded-md bg-base-100/60 px-2.5 py-2"
                >
                  <div className="min-w-0 flex-1 space-y-0.5">
                    <p className="font-medium text-base-content/90">
                      {codeKey ? t(`preview:mod_health.issue_codes.${codeKey}`) : item.code}
                    </p>
                    <p className="text-[11px] text-base-content/75">{item.message}</p>
                    {item.file_path && (
                      <p className="break-all font-mono text-[11px] text-base-content/60">
                        {item.file_path}
                        {item.line === null ? '' : `:${item.line}`}
                        <span className="ml-2 text-base-content/50">({item.code})</span>
                      </p>
                    )}
                  </div>
                  {canOpenIni && (
                    <button
                      type="button"
                      className="btn btn-ghost btn-xs shrink-0 text-base-content/70"
                      onClick={() => void handleOpenIssueIni(item.file_path!)}
                    >
                      {t('preview:mod_health.open_ini')}
                    </button>
                  )}
                </li>
              );
            })}
          </ul>
        )}
      </li>
    );
  };

  const renderOtherIssueRow = (
    entry: (typeof visibleOtherIssues)[number],
    index: number,
    virtualStart?: number,
  ) => {
    const { issue, key, ignored } = entry;
    const codeKey = resolveModHealthIssueTranslationCode(issue.code);
    const libEntry = issue.library_id ? grouped.libsById.get(issue.library_id) : undefined;
    const isBundled =
      issue.code === 'library_bundled_in_mod' &&
      Boolean(issue.file_path) &&
      issue.file_path!.toLowerCase().endsWith('.ini') &&
      !issue.file_path!.toLowerCase().startsWith('buffervalues/');
    const bundledAlreadyElsewhere = Boolean(
      libEntry && (libEntry.shadowed_in_mods || libEntry.duplicate_in_mods),
    );
    const canMoveBundled = isBundled && !bundledAlreadyElsewhere;
    const canQuarantine =
      Boolean(issue.file_path) &&
      !issue.file_path!.startsWith('Core/') &&
      (issue.code === 'duplicate_library_namespace' || (isBundled && bundledAlreadyElsewhere));
    const canRenameNs =
      issue.code === 'duplicate_mod_namespace' &&
      Boolean(issue.file_path?.toLowerCase().endsWith('.ini'));
    const canRepairIni =
      REPAIRABLE_ISSUE_CODES.has(issue.code) &&
      Boolean(issue.file_path?.toLowerCase().endsWith('.ini'));
    const canOpenIni =
      Boolean(modsRoot) && Boolean(issue.file_path?.toLowerCase().endsWith('.ini'));
    const isVirtual = virtualStart !== undefined;

    return (
      <li
        key={`${key}:${index}`}
        data-index={isVirtual ? index : undefined}
        ref={isVirtual ? otherVirtualizer.measureElement : undefined}
        style={isVirtual ? { transform: `translateY(${virtualStart}px)` } : undefined}
        className={`${
          isVirtual
            ? 'absolute left-0 top-0 w-full border-b border-base-content/10 last:border-b-0 '
            : ''
        }px-3 py-2.5 ${ignored ? 'opacity-65' : ''}`}
      >
        <div className="flex flex-wrap items-start justify-between gap-2">
          <div className="min-w-0 flex-1 space-y-0.5">
            <div className="flex flex-wrap items-center gap-1.5">
              <span
                className="font-medium text-base-content"
                title={issue.code}
                data-issue-code={issue.code}
              >
                {codeKey ? t(`preview:mod_health.issue_codes.${codeKey}`) : issue.code}
              </span>
              {ignored && (
                <span className="badge badge-success badge-soft badge-xs">
                  {t('settings:diagnostics.status.ignored')}
                </span>
              )}
            </div>
            <p className="text-[11px] text-base-content/75">{issue.message}</p>
            {issue.file_path && (
              <p className="break-all font-mono text-[11px] text-base-content/60">
                {issue.file_path}
                {issue.line === null ? '' : `:${issue.line}`}
              </p>
            )}
          </div>

          <div className="flex shrink-0 flex-wrap items-center gap-1">
            {canMoveBundled && (
              <button
                type="button"
                className="btn btn-outline btn-xs"
                disabled={busyPaths.has(`move:${issue.file_path}`)}
                onClick={() => void handleMoveBundledLibrary(issue.file_path!)}
              >
                {t('settings:maintenance.mod_diagnostics.move_to_buffer_values')}
              </button>
            )}
            {canQuarantine && (
              <button
                type="button"
                className="btn btn-outline btn-xs"
                disabled={busyPaths.has(issue.file_path!)}
                onClick={() => void handleQuarantineCopy(issue.file_path!)}
              >
                {t('settings:maintenance.runtime_libraries.disable_copy')}
              </button>
            )}
            {canRenameNs && (
              <button
                type="button"
                className="btn btn-outline btn-xs"
                disabled={busyPaths.has(`rename:${issue.file_path}`)}
                onClick={() => void handlePreviewRename(issue.file_path!)}
              >
                {t('settings:maintenance.mod_diagnostics.rename_namespace')}
              </button>
            )}
            {canRepairIni && (
              <button
                type="button"
                className="btn btn-outline btn-xs"
                disabled={busyPaths.has(`repair:${issue.file_path}`)}
                onClick={() => void handlePreviewRepair(issue.file_path!)}
              >
                {t('settings:maintenance.mod_diagnostics.repair_ini')}
              </button>
            )}
            {canOpenIni && (
              <button
                type="button"
                className="btn btn-ghost btn-xs text-base-content/70"
                onClick={() => void handleOpenIssueIni(issue.file_path!)}
              >
                {t('preview:mod_health.open_ini')}
              </button>
            )}
            <button
              type="button"
              className="btn btn-ghost btn-xs btn-square text-base-content/60"
              title={ignored ? t('settings:diagnostics.actions.unignore') : 'Ignore'}
              aria-label={ignored ? t('settings:diagnostics.actions.unignore') : 'Ignore'}
              onClick={() => handleToggleIgnore('ini_audit', key)}
            >
              {ignored ? (
                <Eye size={13} aria-hidden="true" />
              ) : (
                <EyeOff size={13} aria-hidden="true" />
              )}
            </button>
          </div>
        </div>
      </li>
    );
  };

  if (!gameId) {
    return (
      <p className="text-xs text-base-content/65">
        {t('settings:maintenance.mod_diagnostics.no_game')}
      </p>
    );
  }

  if (auditQuery.isError) {
    return (
      <div role="alert" className="alert alert-error py-2 text-xs">
        <span>{formatAppError(auditQuery.error)}</span>
      </div>
    );
  }

  if (auditQuery.isFetching && !report && grouped.dupLibs.length === 0) {
    return (
      <p className="text-xs text-base-content/65">
        {t('settings:maintenance.mod_diagnostics.scanning')}
      </p>
    );
  }

  if (!report && grouped.dupLibs.length === 0) {
    return (
      <p className="text-xs text-base-content/65">
        {t('settings:maintenance.mod_diagnostics.desc')}
      </p>
    );
  }

  const hasAnyVisible =
    issueCategory === 'broken_files'
      ? visibleBrokenGroups.length > 0
      : visibleDupLibs.length > 0 ||
        visibleMissingGroups.length > 0 ||
        visibleOtherIssues.length > 0;

  return (
    <div className="space-y-3 text-xs">
      {/* Summary & Filter Row */}
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex flex-wrap items-center gap-1">
          {issueCategory === 'broken_files'
            ? (
                [
                  ['all', `All ${brokenCounts.all}`],
                  ['corrupt', `Corrupt ${brokenCounts.corrupt}`],
                  ['missing', `Missing ${brokenCounts.missing}`],
                  ['ini', `Unreadable ${brokenCounts.ini}`],
                ] as const
              ).map(([value, label]) => (
                <button
                  key={value}
                  type="button"
                  onClick={() => setBrokenFilter(value)}
                  className={`rounded-md px-2.5 py-1 text-[11px] font-medium transition-colors ${
                    brokenFilter === value
                      ? 'bg-base-content/12 text-base-content'
                      : 'text-base-content/55 hover:bg-base-content/6 hover:text-base-content/80'
                  }`}
                >
                  {label}
                </button>
              ))
            : (
                [
                  ['all', `All ${iniCounts.all}`],
                  ['namespace', `Namespace ${iniCounts.namespace}`],
                  ['duplicate_lib', `Duplicate Lib ${iniCounts.duplicate_lib}`],
                  ['missing_lib', `Missing Lib ${iniCounts.missing_lib}`],
                  ['syntax', `Syntax ${iniCounts.syntax}`],
                ] as const
              ).map(([value, label]) => (
                <button
                  key={value}
                  type="button"
                  onClick={() => setIniFilter(value)}
                  className={`rounded-md px-2.5 py-1 text-[11px] font-medium transition-colors ${
                    iniFilter === value
                      ? 'bg-base-content/12 text-base-content'
                      : 'text-base-content/55 hover:bg-base-content/6 hover:text-base-content/80'
                  }`}
                >
                  {label}
                </button>
              ))}
        </div>

        <div className="flex items-center gap-2 text-[11px] text-base-content/60">
          {grouped.ignoredCount > 0 && (
            <button
              type="button"
              className="btn btn-ghost btn-xs text-[11px] text-base-content/60"
              onClick={() => setShowIgnored((prev) => !prev)}
            >
              {showIgnored ? 'Hide ignored' : `Show ignored (${grouped.ignoredCount})`}
            </button>
          )}
          {report && (
            <span className="tabular-nums">
              {t('settings:maintenance.mod_diagnostics.scanned', {
                count: report.scanned_ini_count,
              })}
            </span>
          )}
        </div>
      </div>

      <IniQuickFixPreview
        renamePreview={renamePreview}
        repairPreview={repairPreview}
        busyKeys={busyPaths}
        onCancelRename={() => setRenamePreview(null)}
        onApplyRename={() => void handleApplyRename()}
        onCancelRepair={() => setRepairPreview(null)}
        onApplyRepair={() => void handleApplyRepair()}
        onRestoreRepair={() => void handleRestoreRepair()}
      />

      {!hasAnyVisible ? (
        <div className="flex items-center gap-2 rounded-lg border border-success/25 bg-success/5 px-3 py-3 text-success">
          <ShieldCheck size={15} aria-hidden="true" />
          <span>
            {grouped.totalCount === 0
              ? t('settings:maintenance.mod_diagnostics.clean')
              : 'No matching issues. Try another filter or rescan'}
          </span>
        </div>
      ) : issueCategory === 'broken_files' ? (
        shouldVirtualizeBroken ? (
          <div
            ref={setBrokenScrollEl}
            className="max-h-[55vh] overflow-y-auto rounded-lg border border-base-content/10 bg-base-200/20"
          >
            <ul
              className="relative w-full"
              style={{ height: `${brokenVirtualizer.getTotalSize()}px` }}
            >
              {brokenVirtualizer.getVirtualItems().map((virtualRow) => {
                const group = visibleBrokenGroups[virtualRow.index];
                return group
                  ? renderBrokenGroupRow(group, {
                      index: virtualRow.index,
                      start: virtualRow.start,
                    })
                  : null;
              })}
            </ul>
          </div>
        ) : (
          <ul className="max-h-[55vh] divide-y divide-base-content/10 overflow-y-auto rounded-lg border border-base-content/10 bg-base-200/20">
            {visibleBrokenGroups.map((group) => renderBrokenGroupRow(group))}
          </ul>
        )
      ) : (
        <div className="space-y-3">
          {(visibleDupLibs.length > 0 || visibleMissingGroups.length > 0) && (
            <ul className="divide-y divide-base-content/10 overflow-hidden rounded-lg border border-base-content/10 bg-base-200/20">
              {visibleDupLibs.map((lib) => (
                <li key={`dup:${lib.id}`} className="space-y-2 px-3 py-3">
                  <div className="flex flex-wrap items-center gap-1.5">
                    <span
                      className="badge badge-xs badge-warning badge-soft"
                      data-issue-code="duplicate_library_namespace"
                    >
                      {t('preview:mod_health.issue_codes.duplicate_library_namespace')}
                    </span>
                    <span className="font-semibold text-base-content">{lib.display_name}</span>
                    <span className="text-[11px] text-base-content/60">
                      {t('settings:maintenance.mod_diagnostics.duplicate_copies_count', {
                        count:
                          (lib.copies?.length ?? 0) ||
                          lib.core_paths.length + lib.mods_paths.length,
                      })}
                    </span>
                  </div>
                  <LibraryCopyList
                    copies={lib.copies ?? []}
                    fallbackModsPaths={lib.mods_paths}
                    shadowedInMods={lib.shadowed_in_mods}
                    busyKeys={busyPaths}
                    fullPath
                    onDisableCopy={(relPath) => void handleQuarantineCopy(relPath)}
                  />
                </li>
              ))}

              {visibleMissingGroups.map(({ key, libName, items }) => (
                <li key={`missing:${key}`} className="px-3 py-2.5">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div className="min-w-0 flex-1 space-y-0.5">
                      <div className="flex flex-wrap items-center gap-1.5">
                        <AlertTriangle
                          size={13}
                          className="shrink-0 text-warning"
                          aria-hidden="true"
                        />
                        <span className="font-semibold text-base-content">{libName}</span>
                        <span className="text-[11px] text-base-content/60">
                          {t('settings:maintenance.mod_diagnostics.missing_used_by', {
                            count: items.length,
                          })}
                        </span>
                      </div>
                      <details>
                        <summary className="cursor-pointer select-none pl-4 text-[11px] text-base-content/60 hover:text-base-content/85">
                          {t('settings:maintenance.mod_diagnostics.show_affected_files', {
                            count: items.length,
                          })}
                        </summary>
                        <ul className="mt-1 max-h-28 space-y-0.5 overflow-y-auto pl-6 font-mono text-[11px] text-base-content/70">
                          {items.map((item, idx) => (
                            <li
                              key={`${item.file_path ?? ''}:${item.line ?? idx}`}
                              className="break-all"
                            >
                              {item.file_path}
                              {item.line === null ? '' : `:${item.line}`}
                            </li>
                          ))}
                        </ul>
                      </details>
                    </div>
                    {onOpenLibraries && (
                      <button
                        type="button"
                        className="btn btn-ghost btn-xs shrink-0 gap-1 text-base-content/75"
                        onClick={onOpenLibraries}
                      >
                        {t('settings:maintenance.mod_diagnostics.open_helpers', 'Open Helpers')}
                        <ExternalLink size={12} aria-hidden="true" />
                      </button>
                    )}
                  </div>
                </li>
              ))}
            </ul>
          )}

          {visibleOtherIssues.length > 0 &&
            (shouldVirtualizeOther ? (
              <div
                ref={setOtherScrollEl}
                className="max-h-[55vh] overflow-y-auto rounded-lg border border-base-content/10 bg-base-200/20"
              >
                <ul
                  className="relative w-full"
                  style={{ height: `${otherVirtualizer.getTotalSize()}px` }}
                >
                  {otherVirtualizer.getVirtualItems().map((virtualRow) => {
                    const entry = visibleOtherIssues[virtualRow.index];
                    return entry
                      ? renderOtherIssueRow(entry, virtualRow.index, virtualRow.start)
                      : null;
                  })}
                </ul>
              </div>
            ) : (
              <ul className="max-h-[55vh] divide-y divide-base-content/10 overflow-y-auto rounded-lg border border-base-content/10 bg-base-200/20">
                {visibleOtherIssues.map((entry, index) => renderOtherIssueRow(entry, index))}
              </ul>
            ))}
        </div>
      )}
    </div>
  );
}

export function WorkspaceModDiagnosticsScanButton({
  gameId,
  isFetching,
  onScan,
}: {
  gameId: string | null;
  isFetching: boolean;
  onScan: () => void;
}) {
  const { t } = useTranslation(['settings']);
  return (
    <button
      type="button"
      className="btn btn-outline btn-sm shrink-0 gap-1.5 whitespace-nowrap"
      disabled={!gameId || isFetching}
      onClick={onScan}
    >
      <RefreshCw size={14} aria-hidden="true" className={isFetching ? 'animate-spin' : undefined} />
      {isFetching
        ? t('settings:maintenance.mod_diagnostics.scanning')
        : t('settings:maintenance.mod_diagnostics.scan')}
    </button>
  );
}
