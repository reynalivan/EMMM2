import { CheckCircle2, Eye, EyeOff, Loader2, RefreshCw, ShieldCheck } from 'lucide-react';
import { type ReactNode, useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useAppStore } from '@/app/store';
import { useActiveGame } from '@/entities/game';
import {
  HeavyModsPanel,
  HeavyModsScanButton,
  openConflictModal,
  ResettingModsDialog,
  RuntimeLibrariesInspectButton,
  RuntimeLibrariesPanel,
  useDiagnosticsSummary,
  WorkspaceModDiagnosticsPanel,
  WorkspaceModDiagnosticsScanButton,
  type IgnorableCategoryId,
} from '@/features/conflict-report';
import { TextureToolsModal } from '@/features/texture-tools';
import { openFolderConflictManagerDialog } from '@/features/workspace-runtime';
import {
  WorkspaceContextBar,
  WorkspacePageContent,
  WorkspacePageFrame,
} from '@/shared/ui/components/layout/WorkspacePageFrame';
import {
  ChecklistGroup as CategoryGroup,
  ChecklistSummaryCard as SummaryCard,
  StatusChecklistRow,
  type ChecklistRowStatus as RowStatus,
  type StatusChecklistRowProps,
} from '@/shared/ui/components/ui/StatusChecklistRow';
import { DiagnosticsModal } from './components/DiagnosticsModal';

function DiagnosticRow({
  warnBadge,
  ...props
}: Omit<StatusChecklistRowProps, 'allowWarnClick' | 'badge'> & { warnBadge?: string }) {
  return <StatusChecklistRow {...props} badge={warnBadge} allowWarnClick={false} />;
}

function formatCheckedTime(timestamp: number): string {
  return new Date(timestamp).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
}

export default function DiagnosticsPage() {
  const { t } = useTranslation(['settings', 'common']);
  const { activeGame } = useActiveGame();
  const gameId = activeGame?.id ?? null;
  const setWorkspaceView = useAppStore((state) => state.setWorkspaceView);

  const [hasScanned, setHasScanned] = useState(false);
  const [lastCheckedAt, setLastCheckedAt] = useState<number | null>(null);
  const [librariesOpen, setLibrariesOpen] = useState(false);
  const [brokenFilesOpen, setBrokenFilesOpen] = useState(false);
  const [iniAuditOpen, setIniAuditOpen] = useState(false);
  const [heavyModsOpen, setHeavyModsOpen] = useState(false);
  const [resettingOpen, setResettingOpen] = useState(false);
  const [optimizeTarget, setOptimizeTarget] = useState<{ path: string; maxDim?: number } | null>(
    null,
  );
  const [runningAll, setRunningAll] = useState(false);
  const [checksDone, setChecksDone] = useState(0);
  const scanRunIdRef = useRef(0);
  const TOTAL_CHECKS = 4;

  const summary = useDiagnosticsSummary(gameId, {
    autoFetchRuntime: hasScanned,
    autoFetchHeavy: hasScanned,
  });
  const {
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
    isIgnored,
    toggleIgnoreCategory,
  } = summary;

  const showResults = hasScanned || Boolean(diagnosticsQuery.data);

  useEffect(() => {
    scanRunIdRef.current += 1;
    setHasScanned(false);
    setLastCheckedAt(null);
    setRunningAll(false);
    setChecksDone(0);
    setLibrariesOpen(false);
    setBrokenFilesOpen(false);
    setIniAuditOpen(false);
    setHeavyModsOpen(false);
    setResettingOpen(false);
    setOptimizeTarget(null);
  }, [gameId]);

  const handleRunFullCheck = async () => {
    if (!gameId) return;
    const runId = ++scanRunIdRef.current;
    setHasScanned(true);
    setRunningAll(true);
    setChecksDone(0);
    const track = (task: Promise<unknown>) =>
      task.finally(() => {
        if (scanRunIdRef.current === runId) {
          setChecksDone((count) => count + 1);
        }
      });
    try {
      await Promise.allSettled([
        track(runtimeQuery.refetch()),
        track(diagnosticsQuery.refetch()),
        track(heavyModsQuery.refetch()),
        track(activeConflicts.refetch()),
      ]);
      if (scanRunIdRef.current === runId) {
        setLastCheckedAt(Date.now());
      }
    } finally {
      if (scanRunIdRef.current === runId) {
        setRunningAll(false);
      }
    }
  };

  const scanPercent = Math.round((checksDone / TOTAL_CHECKS) * 100);
  const resolvedTimestamp = lastCheckedAt ?? (diagnosticsQuery.dataUpdatedAt || null);
  const timeText = resolvedTimestamp ? formatCheckedTime(resolvedTimestamp) : null;

  const summaryText = !gameId
    ? t('settings:diagnostics.summary.no_game')
    : !showResults
      ? t('settings:diagnostics.init.desc')
      : runningAll
        ? t('settings:diagnostics.summary.checking_progress', {
            done: checksDone,
            total: TOTAL_CHECKS,
          })
        : totalAttention > 0
          ? t('settings:diagnostics.summary.review_subtitle', {
              game: activeGame?.name ?? '',
            })
          : t('settings:diagnostics.summary.healthy_subtitle', {
              game: activeGame?.name ?? '',
            });

  const description =
    gameId && showResults ? (
      <div className="space-y-1.5">
        <div className="flex flex-wrap items-center gap-2">
          <span>{summaryText}</span>
          {runningAll && (
            <span className="badge badge-info badge-soft badge-xs gap-1 font-medium">
              <Loader2
                size={10}
                className="animate-spin motion-reduce:animate-none"
                aria-hidden="true"
              />
              {t('settings:diagnostics.actions.checking')}
            </span>
          )}
          {!runningAll && timeText && (
            <span className="text-[11px] text-base-content/60 tabular-nums">
              {t('settings:diagnostics.summary.last_checked', { time: timeText })}
            </span>
          )}
        </div>
        {runningAll && (
          <div className="flex max-w-sm items-center gap-2.5">
            <div
              role="progressbar"
              aria-valuenow={scanPercent}
              aria-valuemin={0}
              aria-valuemax={100}
              className="h-1.5 flex-1 overflow-hidden rounded-full bg-base-content/10"
            >
              <div
                className="h-full rounded-full bg-primary transition-[width] duration-300 ease-out"
                style={{ width: `${Math.max(checksDone > 0 ? scanPercent : 8, 0)}%` }}
              />
            </div>
            <span className="min-w-9 text-right text-[11px] font-medium text-base-content/75 tabular-nums">
              {scanPercent}%
            </span>
          </div>
        )}
      </div>
    ) : (
      summaryText
    );

  const librariesStatus: RowStatus = isIgnored('libraries')
    ? 'ignored'
    : runtimeQuery.isError
      ? 'error'
      : runtimeQuery.data
        ? libConflictCount > 0
          ? 'warn'
          : 'ok'
        : 'idle';
  const brokenFilesStatus: RowStatus = isIgnored('broken_files')
    ? 'ignored'
    : diagnosticsQuery.isError
      ? 'error'
      : diagnosticsQuery.data
        ? brokenFileIssues.length > 0
          ? 'warn'
          : 'ok'
        : 'idle';
  const iniAuditStatus: RowStatus = isIgnored('ini_audit')
    ? 'ignored'
    : diagnosticsQuery.isError
      ? 'error'
      : diagnosticsQuery.data
        ? iniAuditIssues.length > 0
          ? 'warn'
          : 'ok'
        : 'idle';
  const heavyModsStatus: RowStatus = isIgnored('heavy_mods')
    ? 'ignored'
    : heavyModsQuery.isError
      ? 'error'
      : heavyModsQuery.data
        ? heavyModsTotal > 0
          ? 'warn'
          : 'ok'
        : 'idle';
  const hashStatus: RowStatus = isIgnored('hash_conflicts')
    ? 'ignored'
    : activeConflicts.isError
      ? 'error'
      : activeConflicts.data
        ? hashConflictCount > 0
          ? 'warn'
          : 'ok'
        : 'idle';
  const folderStatus: RowStatus = isIgnored('folder_conflicts')
    ? 'ignored'
    : folderConflictCount > 0
      ? 'warn'
      : 'ok';

  const checkingLabel = t('settings:diagnostics.actions.checking');
  const safeLabel = t('settings:diagnostics.status.safe');
  const ignoredLabel = t('settings:diagnostics.status.ignored');
  const failedLabel = t('settings:diagnostics.status.error');
  const reviewLabel = t('settings:diagnostics.actions.review');
  const scanLabel = t('settings:diagnostics.actions.scan');
  const retryLabel = t('settings:diagnostics.actions.retry');
  const closeLabel = t('common:actions.close', 'Close');

  const renderIgnoreFooter = (
    category: IgnorableCategoryId,
    onClose: () => void,
    extra?: ReactNode,
  ) => {
    const ignored = isIgnored(category);
    return (
      <>
        <button
          type="button"
          className={`btn btn-sm gap-1.5 ${ignored ? 'btn-success btn-soft' : 'btn-ghost'}`}
          onClick={() => toggleIgnoreCategory(category)}
        >
          {ignored ? <Eye size={14} aria-hidden="true" /> : <EyeOff size={14} aria-hidden="true" />}
          {ignored
            ? t('settings:diagnostics.actions.unignore')
            : t('settings:diagnostics.actions.ignore')}
        </button>
        <div className="flex flex-wrap items-center gap-2">
          {extra}
          <button type="button" className="btn btn-outline btn-sm" onClick={onClose}>
            {closeLabel}
          </button>
        </div>
      </>
    );
  };

  return (
    <WorkspacePageFrame
      context={
        gameId && showResults ? (
          <WorkspaceContextBar
            description={description}
            actions={
              <button
                type="button"
                className="btn btn-primary btn-sm min-h-10 gap-2 sm:min-h-9"
                disabled={!gameId || runningAll}
                onClick={() => void handleRunFullCheck()}
              >
                <RefreshCw
                  size={14}
                  className={runningAll ? 'animate-spin motion-reduce:animate-none' : undefined}
                  aria-hidden="true"
                />
                {runningAll ? checkingLabel : t('settings:diagnostics.actions.rescan')}
              </button>
            }
          />
        ) : undefined
      }
    >
      <WorkspacePageContent className="max-w-4xl space-y-6">
        {!gameId ? (
          <div className="workspace-surface p-8 text-center text-sm text-base-content/65">
            {t('settings:diagnostics.summary.no_game')}
          </div>
        ) : !showResults ? (
          <div className="mx-auto flex max-w-2xl flex-col items-center justify-center gap-6 rounded-2xl border border-base-content/10 bg-base-200/30 px-6 py-14 text-center sm:px-10 sm:py-16">
            <div className="flex h-16 w-16 items-center justify-center rounded-2xl border border-primary/25 bg-primary/12 text-primary">
              <ShieldCheck size={30} strokeWidth={1.75} aria-hidden="true" />
            </div>
            <div className="max-w-lg space-y-2">
              <h2 className="text-xl font-semibold tracking-tight text-base-content sm:text-2xl">
                {t('settings:diagnostics.init.title')}
              </h2>
              <p className="text-sm leading-relaxed text-base-content/65">
                {t('settings:diagnostics.init.desc')}
              </p>
            </div>
            <div className="grid w-full grid-cols-2 gap-2 text-left sm:grid-cols-3">
              {[
                t('settings:diagnostics.rows.libraries.title'),
                t('settings:diagnostics.rows.broken_files.title'),
                t('settings:diagnostics.rows.ini_audit.title'),
                t('settings:diagnostics.rows.heavy_mods.title'),
                t('settings:diagnostics.rows.hash_conflicts.title'),
                t('settings:diagnostics.rows.folder_conflicts.title'),
              ].map((label) => (
                <div
                  key={label}
                  className="flex items-center gap-2 rounded-lg border border-base-content/8 bg-base-100/50 px-3 py-2 text-xs font-medium text-base-content/75"
                >
                  <CheckCircle2
                    size={13}
                    className="shrink-0 text-base-content/40"
                    aria-hidden="true"
                  />
                  <span className="truncate">{label}</span>
                </div>
              ))}
            </div>
            <button
              type="button"
              className="btn btn-primary h-11 gap-2 px-7 text-sm font-semibold"
              onClick={() => void handleRunFullCheck()}
            >
              <ShieldCheck size={16} aria-hidden="true" />
              {t('settings:diagnostics.actions.start_scan')}
            </button>
          </div>
        ) : (
          <>
            <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
              <SummaryCard
                label={t('settings:diagnostics.summary.card_total')}
                value={totalAttention}
                tone={totalAttention > 0 ? 'primary' : 'success'}
              />
              <SummaryCard
                label={t('settings:diagnostics.summary.card_errors')}
                value={totalErrors}
                tone={totalErrors > 0 ? 'error' : 'neutral'}
              />
              <SummaryCard
                label={t('settings:diagnostics.summary.card_potential')}
                value={totalPotential}
                tone={totalPotential > 0 ? 'warning' : 'neutral'}
              />
            </div>

            <CategoryGroup title={t('settings:diagnostics.groups.libraries_ini')}>
              <DiagnosticRow
                status={librariesStatus}
                loading={runtimeQuery.isFetching}
                checkingLabel={checkingLabel}
                failedLabel={failedLabel}
                title={t('settings:diagnostics.rows.libraries.title')}
                detail={
                  librariesStatus === 'ignored'
                    ? t('settings:diagnostics.status.ignored_desc')
                    : runtimeQuery.data && libConflictCount === 0
                      ? t('settings:diagnostics.rows.libraries.ok', { count: installedLibCount })
                      : t('settings:diagnostics.rows.libraries.idle')
                }
                warnBadge={
                  librariesStatus === 'warn' && libConflictCount > 0
                    ? t('settings:diagnostics.rows.libraries.warn', { count: libConflictCount })
                    : undefined
                }
                safeLabel={safeLabel}
                ignoredLabel={ignoredLabel}
                actionLabel={
                  librariesStatus === 'error'
                    ? retryLabel
                    : librariesStatus === 'warn'
                      ? reviewLabel
                      : scanLabel
                }
                onAction={() => {
                  if (librariesStatus === 'error') {
                    void runtimeQuery.refetch();
                    return;
                  }
                  setLibrariesOpen(true);
                }}
                onRowClick={() => setLibrariesOpen(true)}
              />
              <DiagnosticRow
                status={brokenFilesStatus}
                loading={diagnosticsQuery.isFetching}
                checkingLabel={checkingLabel}
                failedLabel={failedLabel}
                title={t('settings:diagnostics.rows.broken_files.title')}
                detail={
                  brokenFilesStatus === 'ignored'
                    ? t('settings:diagnostics.status.ignored_desc')
                    : brokenFilesStatus === 'ok'
                      ? t('settings:diagnostics.rows.broken_files.ok')
                      : t('settings:diagnostics.rows.broken_files.desc')
                }
                warnBadge={
                  brokenFilesStatus === 'warn' && brokenFileIssues.length > 0
                    ? t('settings:diagnostics.summary.breakdown', {
                        errors: brokenFileErrorCount,
                        potential: brokenFilePotentialCount,
                      })
                    : undefined
                }
                safeLabel={safeLabel}
                ignoredLabel={ignoredLabel}
                actionLabel={
                  brokenFilesStatus === 'error'
                    ? retryLabel
                    : brokenFilesStatus === 'warn'
                      ? reviewLabel
                      : scanLabel
                }
                onAction={() => {
                  if (brokenFilesStatus === 'error') {
                    void diagnosticsQuery.refetch();
                    return;
                  }
                  setBrokenFilesOpen(true);
                }}
                onRowClick={() => setBrokenFilesOpen(true)}
              />
              <DiagnosticRow
                status={iniAuditStatus}
                loading={diagnosticsQuery.isFetching}
                checkingLabel={checkingLabel}
                failedLabel={failedLabel}
                title={t('settings:diagnostics.rows.ini_audit.title')}
                detail={
                  iniAuditStatus === 'ignored'
                    ? t('settings:diagnostics.status.ignored_desc')
                    : diagnosticsQuery.data && iniAuditIssues.length === 0
                      ? t('settings:diagnostics.rows.ini_audit.ok', {
                          count: diagnosticsQuery.data.scanned_ini_count,
                        })
                      : t('settings:diagnostics.rows.ini_audit.idle')
                }
                warnBadge={
                  iniAuditStatus === 'warn' && diagnosticsQuery.data && iniAuditIssues.length > 0
                    ? t('settings:diagnostics.summary.breakdown', {
                        errors: iniErrorCount,
                        potential: iniPotentialCount,
                      })
                    : undefined
                }
                safeLabel={safeLabel}
                ignoredLabel={ignoredLabel}
                actionLabel={
                  iniAuditStatus === 'error'
                    ? retryLabel
                    : iniAuditStatus === 'warn'
                      ? reviewLabel
                      : scanLabel
                }
                onAction={() => {
                  if (iniAuditStatus === 'error') {
                    void diagnosticsQuery.refetch();
                    return;
                  }
                  setIniAuditOpen(true);
                }}
                onRowClick={() => setIniAuditOpen(true)}
              />
              <DiagnosticRow
                status="idle"
                loading={false}
                checkingLabel={checkingLabel}
                failedLabel={failedLabel}
                title={t('settings:diagnostics.rows.resetting_mods.title', {
                  defaultValue: 'Mods that reset on restart',
                })}
                detail={t('settings:diagnostics.rows.resetting_mods.desc', {
                  defaultValue:
                    'Detect and upgrade mods that forget toggle choices after game restart',
                })}
                safeLabel={safeLabel}
                ignoredLabel={ignoredLabel}
                actionLabel={reviewLabel}
                onAction={() => setResettingOpen(true)}
                onRowClick={() => setResettingOpen(true)}
              />
            </CategoryGroup>

            <CategoryGroup title={t('settings:diagnostics.groups.performance')}>
              <DiagnosticRow
                status={heavyModsStatus}
                loading={heavyModsQuery.isFetching}
                checkingLabel={checkingLabel}
                failedLabel={failedLabel}
                title={t('settings:diagnostics.rows.heavy_mods.title')}
                detail={
                  heavyModsStatus === 'ignored'
                    ? t('settings:diagnostics.status.ignored_desc')
                    : heavyModsStatus === 'ok' && heavyModsQuery.data
                      ? t('settings:diagnostics.rows.heavy_mods.ok', {
                          count: heavyModsQuery.data.scanned_mod_count,
                        })
                      : t('settings:diagnostics.rows.heavy_mods.desc')
                }
                warnBadge={
                  heavyModsStatus === 'warn' && heavyModsQuery.data && heavyModsTotal > 0
                    ? heavyModsQuery.data.overkill_count > 0
                      ? t('settings:diagnostics.rows.heavy_mods.warn_split', {
                          overkill: heavyModsQuery.data.overkill_count,
                          heavy: heavyModsQuery.data.heavy_count,
                        })
                      : t('settings:diagnostics.rows.heavy_mods.warn_heavy', {
                          count: heavyModsTotal,
                        })
                    : undefined
                }
                safeLabel={safeLabel}
                ignoredLabel={ignoredLabel}
                actionLabel={
                  heavyModsStatus === 'error'
                    ? retryLabel
                    : heavyModsStatus === 'warn'
                      ? reviewLabel
                      : scanLabel
                }
                onAction={() => {
                  if (heavyModsStatus === 'error') {
                    void heavyModsQuery.refetch();
                    return;
                  }
                  setHeavyModsOpen(true);
                }}
                onRowClick={() => setHeavyModsOpen(true)}
              />
            </CategoryGroup>

            <CategoryGroup title={t('settings:diagnostics.groups.conflicts')}>
              <DiagnosticRow
                status={hashStatus}
                loading={activeConflicts.isFetching}
                checkingLabel={checkingLabel}
                failedLabel={failedLabel}
                title={t('settings:diagnostics.rows.hash_conflicts.title')}
                detail={
                  activeConflicts.isFetching
                    ? checkingLabel
                    : hashStatus === 'ignored'
                      ? t('settings:diagnostics.status.ignored_desc')
                      : hashStatus === 'ok'
                        ? t('settings:diagnostics.rows.hash_conflicts.ok')
                        : t('settings:diagnostics.rows.hash_conflicts.desc')
                }
                warnBadge={
                  hashStatus === 'warn' && hashConflictCount > 0
                    ? t('settings:diagnostics.rows.hash_conflicts.warn', {
                        count: hashConflictCount,
                      })
                    : undefined
                }
                safeLabel={safeLabel}
                ignoredLabel={ignoredLabel}
                actionLabel={
                  hashStatus === 'error'
                    ? retryLabel
                    : hashStatus === 'warn'
                      ? reviewLabel
                      : scanLabel
                }
                onAction={() => {
                  if (hashStatus === 'warn') {
                    openConflictModal();
                    return;
                  }
                  void activeConflicts.refetch();
                }}
                onRowClick={hashConflictCount > 0 ? () => openConflictModal() : undefined}
              />
              <DiagnosticRow
                status={folderStatus}
                loading={false}
                checkingLabel={checkingLabel}
                failedLabel={failedLabel}
                title={t('settings:diagnostics.rows.folder_conflicts.title')}
                detail={
                  folderStatus === 'ignored'
                    ? t('settings:diagnostics.status.ignored_desc')
                    : folderStatus === 'ok'
                      ? t('settings:diagnostics.rows.folder_conflicts.ok')
                      : t('settings:diagnostics.rows.folder_conflicts.desc')
                }
                warnBadge={
                  folderStatus === 'warn' && folderConflictCount > 0
                    ? t('settings:diagnostics.rows.folder_conflicts.warn', {
                        count: folderConflictCount,
                      })
                    : undefined
                }
                safeLabel={safeLabel}
                ignoredLabel={ignoredLabel}
                actionLabel={folderStatus === 'warn' ? reviewLabel : scanLabel}
                onAction={() => openFolderConflictManagerDialog()}
                onRowClick={() => openFolderConflictManagerDialog()}
              />
            </CategoryGroup>
          </>
        )}
      </WorkspacePageContent>

      {gameId && (
        <>
          <DiagnosticsModal
            open={librariesOpen}
            title={t('settings:diagnostics.rows.libraries.title')}
            description={t('settings:maintenance.runtime_libraries.desc')}
            size="wide"
            bodyClassName="flex min-h-0 flex-1 flex-col overflow-hidden"
            headerAction={
              <RuntimeLibrariesInspectButton
                gameId={gameId}
                isFetching={runtimeQuery.isFetching}
                onInspect={() => void runtimeQuery.refetch()}
              />
            }
            footer={renderIgnoreFooter('libraries', () => setLibrariesOpen(false))}
            onClose={() => setLibrariesOpen(false)}
          >
            <RuntimeLibrariesPanel gameId={gameId} hideDiagnosticsBanner />
          </DiagnosticsModal>

          <DiagnosticsModal
            open={brokenFilesOpen}
            title={t('settings:diagnostics.rows.broken_files.title')}
            description={t('settings:diagnostics.rows.broken_files.desc')}
            headerAction={
              <WorkspaceModDiagnosticsScanButton
                gameId={gameId}
                isFetching={diagnosticsQuery.isFetching}
                onScan={() => void diagnosticsQuery.refetch()}
              />
            }
            footer={renderIgnoreFooter('broken_files', () => setBrokenFilesOpen(false))}
            onClose={() => setBrokenFilesOpen(false)}
          >
            <WorkspaceModDiagnosticsPanel
              gameId={gameId}
              modsRoot={activeGame?.mod_path ?? null}
              query={diagnosticsQuery}
              issueCategory="broken_files"
            />
          </DiagnosticsModal>

          <DiagnosticsModal
            open={iniAuditOpen}
            title={t('settings:diagnostics.rows.ini_audit.title')}
            description={t('settings:diagnostics.rows.ini_audit.idle')}
            headerAction={
              <WorkspaceModDiagnosticsScanButton
                gameId={gameId}
                isFetching={diagnosticsQuery.isFetching}
                onScan={() => void diagnosticsQuery.refetch()}
              />
            }
            footer={renderIgnoreFooter('ini_audit', () => setIniAuditOpen(false))}
            onClose={() => setIniAuditOpen(false)}
          >
            <WorkspaceModDiagnosticsPanel
              gameId={gameId}
              modsRoot={activeGame?.mod_path ?? null}
              query={diagnosticsQuery}
              issueCategory="ini_audit"
              onOpenLibraries={() => {
                setIniAuditOpen(false);
                setLibrariesOpen(true);
              }}
            />
          </DiagnosticsModal>

          <DiagnosticsModal
            open={heavyModsOpen}
            title={t('settings:diagnostics.rows.heavy_mods.title')}
            description={t('settings:diagnostics.rows.heavy_mods.desc')}
            headerAction={
              <HeavyModsScanButton
                gameId={gameId}
                isFetching={heavyModsQuery.isFetching}
                onScan={() => void heavyModsQuery.refetch()}
              />
            }
            footer={renderIgnoreFooter('heavy_mods', () => setHeavyModsOpen(false))}
            onClose={() => setHeavyModsOpen(false)}
          >
            <HeavyModsPanel
              gameId={gameId}
              modsRoot={activeGame?.mod_path ?? null}
              report={heavyModsQuery.data}
              isFetching={heavyModsQuery.isFetching}
              isError={heavyModsQuery.isError}
              error={heavyModsQuery.error}
              onRefresh={() => heavyModsQuery.refetch()}
              onOptimizeMod={(absPath, maxDim) => {
                setHeavyModsOpen(false);
                setOptimizeTarget({ path: absPath, maxDim });
              }}
              onOpenStorageOptimizer={() => {
                setHeavyModsOpen(false);
                setWorkspaceView('storage-optimizer');
              }}
            />
          </DiagnosticsModal>

          <ResettingModsDialog
            open={resettingOpen}
            gameId={gameId}
            onClose={() => setResettingOpen(false)}
          />

          {optimizeTarget && (
            <TextureToolsModal
              open
              gameId={gameId}
              targetPath={optimizeTarget.path}
              initialMaxDim={optimizeTarget.maxDim}
              autoScan
              onChanged={() => {
                void heavyModsQuery.refetch();
              }}
              onClose={() => setOptimizeTarget(null)}
            />
          )}
        </>
      )}
    </WorkspacePageFrame>
  );
}
