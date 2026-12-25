/**
 * Main container for Epic 9: Duplicate Scanner UI.
 * Displays duplicate groups with resolution controls.
 * Covers: TC-9.5-01, TC-9.5-02, TC-9.5-03 (UI presentation and user actions)
 */

import { formatAppError } from '../../../shared/lib/appError';
import {
  forwardRef,
  useCallback,
  useEffect,
  useImperativeHandle,
  useMemo,
  useRef,
  useState,
} from 'react';
import {
  AlertCircle,
  ArrowUpDown,
  ChevronDown,
  Link2,
  Loader2,
  Search,
  ShieldAlert,
  Sparkles,
  X,
} from 'lucide-react';
import { useDedupMemberContexts, useDedupReport, useResolveDuplicates } from '../hooks/useDedup';
import { useSettings } from '@/entities/settings';
import type { DuplicateSelection, ResolutionRequest } from '@/entities/workspace';
import {
  buildContextMap,
  buildGroupTabCounts,
  buildResolutionRequests,
  calculateReportExactReclaimableBytes,
  calculateSelectionSavingsBytes,
  DuplicateResolutionConflictError,
  filterAndSortDuplicateGroups,
  pickRecommendedKeeper,
  type DupGroupSortMode,
  type DupTabCounts,
} from '../utils/resolutionRequests';
import DuplicateTable from './DuplicateTable';
import GroupComparisonModal from './GroupComparisonModal';
import ResolutionModal from './ResolutionModal';
import { toast } from '@/shared/ui/toast';
import { useTranslation } from 'react-i18next';
import WorkspacePanelSkeleton from '@/shared/ui/components/ui/WorkspacePanelSkeleton';
import { commands } from '@/shared/api/tauri/bindings';
import { canonicalPathKey } from '@/shared/lib/pathKey';
import { formatBytes } from '../../../shared/lib/utils/formatters';

interface Props {
  activeFilter?: 'all' | 'high' | 'medium' | 'low';
  onFilterChange?: (tab: 'all' | 'high' | 'medium' | 'low') => void;
  tabCounts?: DupTabCounts | null;
  gameId?: string;
  showApplyAction?: boolean;
  onActionStateChange?: (state: DuplicateReportActionState) => void;
  onTabCountsChange?: (counts: DupTabCounts) => void;
}

export interface DuplicateReportActionState {
  selectionCount: number;
  isApplying: boolean;
}

export interface DuplicateReportHandle {
  requestApply: () => void;
}

const DuplicateReport = forwardRef<DuplicateReportHandle, Props>(function DuplicateReport(
  {
    activeFilter = 'all',
    onFilterChange,
    tabCounts: externalTabCounts,
    gameId = '',
    showApplyAction = true,
    onActionStateChange,
    onTabCountsChange,
  },
  ref,
) {
  const { t } = useTranslation(['scanner']);
  const { data: report, isLoading, error } = useDedupReport(gameId);
  const memberContextsQuery = useDedupMemberContexts?.(gameId);
  const { settings } = useSettings();
  const safeModeActive = Boolean(gameId && settings?.safety?.runtime_safe_mode_by_game?.[gameId]);
  const { mutate: resolve, isPending } = useResolveDuplicates();

  const [selections, setSelections] = useState<Map<string, DuplicateSelection>>(new Map());
  const [showModal, setShowModal] = useState(false);
  const [inspectedGroupId, setInspectedGroupId] = useState<string | null>(null);
  const [searchQuery, setSearchQuery] = useState('');
  const [sortMode, setSortMode] = useState<DupGroupSortMode>('savings_desc');

  const gameIdRef = useRef(gameId);
  const scanIdRef = useRef(report?.scanId);
  useEffect(() => {
    gameIdRef.current = gameId;
    scanIdRef.current = report?.scanId;
  }, [gameId, report?.scanId]);

  useEffect(() => {
    setSelections(new Map());
    setShowModal(false);
    setInspectedGroupId(null);
  }, [gameId, report?.scanId]);

  const contextMap = useMemo(
    () => buildContextMap(memberContextsQuery?.data),
    [memberContextsQuery?.data],
  );

  const {
    safeGroups,
    visibleGroups: filteredGroups,
    hiddenUnsafeCount,
  } = useMemo(
    () =>
      filterAndSortDuplicateGroups(report?.groups ?? [], {
        confidenceFilter: activeFilter,
        searchQuery,
        sortMode,
        hideUnsafe: safeModeActive,
      }),
    [activeFilter, report?.groups, safeModeActive, searchQuery, sortMode],
  );

  const tabCounts = useMemo(() => buildGroupTabCounts(safeGroups), [safeGroups]);
  useEffect(() => {
    onTabCountsChange?.(tabCounts);
  }, [onTabCountsChange, tabCounts]);

  const exactReclaimableBytes = useMemo(
    () => calculateReportExactReclaimableBytes(safeGroups),
    [safeGroups],
  );
  const selectedSavingsBytes = useMemo(
    () => (report ? calculateSelectionSavingsBytes(selections, report.groups) : 0),
    [report, selections],
  );

  const handleActionChange = useCallback((groupId: string, action: DuplicateSelection) => {
    setSelections((current) => {
      const next = new Map(current);
      if (action === null) {
        next.delete(groupId);
      } else {
        next.set(groupId, action);
      }
      return next;
    });
  }, []);

  const handleAutoChooseExact = useCallback(
    (mode: 'Keep' | 'Hardlink') => {
      if (!report) return;
      const next = new Map(selections);
      const keepers = new Set<string>();
      const losers = new Set<string>();
      try {
        for (const request of buildResolutionRequests(next, report.groups)) {
          if (request.action !== 'keepA' && request.action !== 'hardlink') continue;
          keepers.add(canonicalPathKey(request.folderA) ?? request.folderA);
          losers.add(canonicalPathKey(request.folderB) ?? request.folderB);
        }
      } catch (err) {
        if (!(err instanceof DuplicateResolutionConflictError)) throw err;
        toast.warning(t('scanner:report.conflicting_choices'));
        return;
      }

      let added = 0;
      for (const group of safeGroups) {
        if (group.confidenceScore !== 100 || next.has(group.groupId)) continue;
        const keeper = pickRecommendedKeeper(group, contextMap);
        if (!keeper) continue;
        const keeperKey = canonicalPathKey(keeper.folderPath) ?? keeper.folderPath;
        const loserKeys = group.members
          .filter((member) => member.folderPath !== keeper.folderPath)
          .map((member) => canonicalPathKey(member.folderPath) ?? member.folderPath);

        if (losers.has(keeperKey)) continue;
        if (loserKeys.some((key) => losers.has(key) || keepers.has(key))) continue;

        next.set(group.groupId, { type: mode, targetPath: keeper.folderPath });
        keepers.add(keeperKey);
        for (const key of loserKeys) losers.add(key);
        added += 1;
      }
      if (added === 0) {
        toast.info(t('scanner:report.auto_select_none'));
        return;
      }
      setSelections(next);
      toast.success(
        t(
          mode === 'Hardlink'
            ? 'scanner:report.auto_hardlinked_toast'
            : 'scanner:report.auto_selected_toast',
          { count: added },
        ),
      );
    },
    [contextMap, report, safeGroups, selections, t],
  );

  const handleClearSelections = useCallback(() => {
    setSelections(new Map());
  }, []);

  const handleOpenFolder = useCallback(
    (folderPath: string) => {
      if (!gameId) return;
      void commands.openInExplorer(gameId, folderPath).catch((openError) => {
        toast.error(formatAppError(openError));
      });
    },
    [gameId],
  );

  const handleApplyAll = useCallback(() => {
    if (selections.size === 0) {
      toast.warning(t('scanner:report.no_actions_selected'));
      return;
    }

    try {
      if (!report || buildResolutionRequests(selections, report.groups).length === 0) {
        toast.warning(t('scanner:report.no_actions_selected'));
        return;
      }
    } catch (error) {
      if (!(error instanceof DuplicateResolutionConflictError)) throw error;
      toast.warning(t('scanner:report.conflicting_choices'));
      return;
    }
    setShowModal(true);
  }, [report, selections, t]);

  useImperativeHandle(ref, () => ({ requestApply: handleApplyAll }), [handleApplyAll]);

  useEffect(() => {
    onActionStateChange?.({ selectionCount: selections.size, isApplying: isPending });
  }, [isPending, onActionStateChange, selections.size]);

  const convertSelectionsToRequests = (): ResolutionRequest[] =>
    report ? buildResolutionRequests(selections, report.groups) : [];

  const handleConfirm = () => {
    if (!report) return;

    let requests: ResolutionRequest[];
    try {
      requests = convertSelectionsToRequests();
    } catch (error) {
      if (!(error instanceof DuplicateResolutionConflictError)) throw error;
      toast.warning(t('scanner:report.conflicting_choices'));
      return;
    }
    if (requests.length === 0 || isPending) {
      if (!isPending) toast.warning(t('scanner:report.no_actions_selected'));
      return;
    }
    const submittedGameId = gameId;
    const submittedScanId = report.scanId;
    resolve(
      { requests, gameId: report.gameId },
      {
        onSuccess: (summary) => {
          if (gameIdRef.current !== submittedGameId || scanIdRef.current !== submittedScanId) {
            return;
          }
          setShowModal(false);
          if (summary.failed === 0) {
            setSelections(new Map());
            return;
          }

          const failedGroupIds = new Set(summary.errors.map((entry) => entry.groupId));
          if (failedGroupIds.size > 0) {
            setSelections(
              (current) => new Map([...current].filter(([groupId]) => failedGroupIds.has(groupId))),
            );
          }
        },
      },
    );
  };

  const handleCancel = () => {
    setShowModal(false);
  };

  if (isLoading) {
    return (
      <div className="space-y-4" aria-busy="true" role="status">
        <WorkspacePanelSkeleton variant="list" />
        <p className="text-center text-sm text-base-content/60">{t('scanner:report.loading')}</p>
      </div>
    );
  }

  if (error) {
    return (
      <div className="alert alert-error">
        <AlertCircle className="w-5 h-5" />
        <div>
          <h3 className="font-bold">{t('scanner:report.error_title')}</h3>
          <div className="text-xs">{formatAppError(error)}</div>
        </div>
      </div>
    );
  }

  if (!report) {
    return (
      <div className="alert alert-info">
        <AlertCircle className="w-5 h-5" />
        <div>
          <h3 className="font-bold">{t('scanner:report.no_results')}</h3>
          <div className="text-sm">{t('scanner:report.no_results_desc')}</div>
        </div>
      </div>
    );
  }

  if (report.groups.length === 0) {
    return (
      <div className="alert alert-success">
        <AlertCircle className="w-5 h-5" />
        <div>
          <h3 className="font-bold">{t('scanner:report.clean_title')}</h3>
          <div className="text-sm">{t('scanner:report.clean_desc')}</div>
        </div>
      </div>
    );
  }

  const hasExactGroups = safeGroups.some((g) => g.confidenceScore === 100);
  const tabButtonCounts = externalTabCounts ?? tabCounts;

  return (
    <div className="flex flex-col gap-4">
      {hiddenUnsafeCount > 0 && (
        <div className="alert alert-warning text-xs py-2" role="status">
          <ShieldAlert className="w-4 h-4 shrink-0" />
          <span>{t('scanner:report.safe_mode_hidden', { count: hiddenUnsafeCount })}</span>
        </div>
      )}

      <div className="flex flex-wrap items-center justify-between gap-2 text-xs text-base-content/65">
        <div className="flex flex-wrap items-center gap-2 tabular-nums">
          <span>
            {t('scanner:report.groups_count', {
              count: safeGroups.length.toLocaleString(),
              defaultValue: '{{count}} groups',
            })}
          </span>
          {exactReclaimableBytes > 0 && (
            <span className="badge badge-sm badge-success badge-soft font-mono">
              {t('scanner:report.reclaimable_summary', {
                size: formatBytes(exactReclaimableBytes),
              })}
            </span>
          )}
          {selectedSavingsBytes > 0 && (
            <span className="badge badge-sm badge-primary badge-soft font-mono">
              {t('scanner:report.selected_savings', {
                size: formatBytes(selectedSavingsBytes),
              })}
            </span>
          )}
        </div>
        {selections.size > 0 && (
          <button
            type="button"
            className="btn btn-ghost btn-xs gap-1 text-base-content/70"
            onClick={handleClearSelections}
            disabled={isPending}
          >
            <X size={13} aria-hidden="true" />
            {t('scanner:report.clear_selections')}
          </button>
        )}
        {showApplyAction && (
          <DuplicateReportApplyButton
            selectionCount={selections.size}
            isApplying={isPending}
            onApply={handleApplyAll}
          />
        )}
      </div>

      <div className="space-y-2.5">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <label className="input input-sm input-bordered flex w-full items-center gap-2 sm:max-w-xs">
            <Search className="h-3.5 w-3.5 shrink-0 opacity-60" aria-hidden="true" />
            <input
              type="search"
              className="grow"
              value={searchQuery}
              onChange={(event) => setSearchQuery(event.target.value)}
              placeholder={t('scanner:optimizer.search_placeholder')}
            />
          </label>
          <div className="flex flex-wrap items-center gap-2">
            {hasExactGroups && (
              <details className="dropdown dropdown-end">
                <summary className="btn btn-outline btn-sm gap-1.5">
                  <Sparkles size={14} aria-hidden="true" />
                  {t('scanner:report.auto_resolve_menu')}
                  <ChevronDown size={13} aria-hidden="true" />
                </summary>
                <ul className="dropdown-content menu bg-base-100 rounded-box z-20 mt-1 w-72 border border-base-content/10 p-1.5 shadow-md">
                  <li>
                    <button
                      type="button"
                      className="flex flex-col items-start gap-0.5 py-2"
                      disabled={isPending}
                      onClick={(event) => {
                        handleAutoChooseExact('Hardlink');
                        event.currentTarget.closest('details')?.removeAttribute('open');
                      }}
                    >
                      <span className="flex items-center gap-1.5 font-medium text-base-content">
                        <Link2 size={14} className="text-info" aria-hidden="true" />
                        {t('scanner:report.auto_hardlink_exact')}
                      </span>
                      <span className="pl-5 text-[11px] font-normal text-base-content/60">
                        {t(
                          'scanner:report.auto_hardlink_hint',
                          'Keep both mods, share disk space (0 deleted)',
                        )}
                      </span>
                    </button>
                  </li>
                  <li>
                    <button
                      type="button"
                      className="flex flex-col items-start gap-0.5 py-2"
                      disabled={isPending}
                      onClick={(event) => {
                        handleAutoChooseExact('Keep');
                        event.currentTarget.closest('details')?.removeAttribute('open');
                      }}
                    >
                      <span className="flex items-center gap-1.5 font-medium text-base-content">
                        <Sparkles size={14} aria-hidden="true" />
                        {t('scanner:report.auto_select_exact')}
                      </span>
                      <span className="pl-5 text-[11px] font-normal text-base-content/60">
                        {t(
                          'scanner:report.auto_select_hint',
                          'Move identical extra copies to Recycle Bin',
                        )}
                      </span>
                    </button>
                  </li>
                </ul>
              </details>
            )}
            <div className="flex items-center gap-1.5">
              <ArrowUpDown className="h-3.5 w-3.5 text-base-content/60" aria-hidden="true" />
              <select
                className="select select-sm select-bordered"
                value={sortMode}
                onChange={(event) => setSortMode(event.target.value as DupGroupSortMode)}
                aria-label={t('scanner:optimizer.sort_label')}
              >
                <option value="savings_desc">{t('scanner:optimizer.sort_savings_desc')}</option>
                <option value="confidence_desc">
                  {t('scanner:optimizer.sort_confidence_desc')}
                </option>
                <option value="name_asc">{t('scanner:optimizer.sort_name_asc')}</option>
              </select>
            </div>
          </div>
        </div>

        {onFilterChange && (
          <div
            role="tablist"
            aria-label={t('scanner:optimizer.filter_label')}
            className="flex flex-wrap gap-1"
          >
            {(['all', 'high', 'medium', 'low'] as const).map((tab) => {
              const active = activeFilter === tab;
              return (
                <button
                  key={tab}
                  type="button"
                  role="tab"
                  aria-selected={active}
                  className={`rounded-md px-2.5 py-1 text-xs font-medium tabular-nums transition-[transform,background-color,color] duration-150 ease-out active:scale-[0.97] motion-reduce:transform-none ${
                    active
                      ? 'bg-base-content/12 text-base-content'
                      : 'text-base-content/60 hover:bg-base-content/6 hover:text-base-content'
                  }`}
                  onClick={() => onFilterChange(tab)}
                >
                  {t(`scanner:optimizer.tabs.${tab}`)}{' '}
                  <span className="text-base-content/55">{tabButtonCounts[tab]}</span>
                </button>
              );
            })}
          </div>
        )}
      </div>

      <DuplicateTable
        groups={filteredGroups}
        gameId={gameId}
        selections={selections}
        onSelectionChange={handleActionChange}
        memberContexts={contextMap}
        onInspectGroup={gameId ? setInspectedGroupId : undefined}
        onOpenFolder={gameId ? handleOpenFolder : undefined}
        disabled={isPending}
      />

      <ResolutionModal
        isOpen={showModal}
        selections={selections}
        groups={report.groups}
        onConfirm={handleConfirm}
        onCancel={handleCancel}
        isPending={isPending}
      />

      {gameId && (
        <GroupComparisonModal
          isOpen={inspectedGroupId !== null}
          gameId={gameId}
          groupId={inspectedGroupId}
          onClose={() => setInspectedGroupId(null)}
        />
      )}
    </div>
  );
});

DuplicateReport.displayName = 'DuplicateReport';

interface DuplicateReportApplyButtonProps {
  selectionCount: number;
  isApplying: boolean;
  onApply: () => void;
  className?: string;
}

export function DuplicateReportApplyButton({
  selectionCount,
  isApplying,
  onApply,
  className,
}: DuplicateReportApplyButtonProps) {
  const { t } = useTranslation(['scanner']);

  return (
    <button
      className={`btn btn-primary btn-sm gap-2 whitespace-nowrap ${className ?? ''}`}
      onClick={onApply}
      disabled={selectionCount === 0 || isApplying}
    >
      {isApplying ? (
        <>
          <Loader2 className="h-4 w-4 animate-spin" />
          {t('scanner:report.applying')}
        </>
      ) : (
        t('scanner:report.apply_actions', { count: selectionCount })
      )}
    </button>
  );
}

export default DuplicateReport;
