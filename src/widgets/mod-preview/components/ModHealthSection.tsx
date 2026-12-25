import { useQueryClient } from '@tanstack/react-query';
import { useEffect, useMemo, useRef, useState } from 'react';
import {
  Columns2,
  ChevronRight,
  GitMerge,
  Layers,
  RefreshCw,
  ShieldAlert,
  ShieldCheck,
  Sparkles,
} from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { resolveModHealthIssueTranslationCode } from '@/entities/mod';
import { IniQuickFixPreview } from '@/features/conflict-report';
import { TextureToolsModal } from '@/features/texture-tools';
import {
  commands,
  type IniRepairPreviewDto,
  type NamespaceRenamePreviewDto,
} from '@/shared/api/tauri/bindings';
import type { ModPerfTier } from '@/shared/api/tauri/bindings.gen';
import { formatAppError } from '@/shared/lib/appError';
import { publishQueryInvalidations } from '@/shared/lib/queryRefresh';
import { useToastStore } from '@/shared/ui/toast';
import { LogicCompareModal, type LogicCompareEntry } from './LogicCompareModal';
import { MultiIniMergeModal } from './MultiIniMergeModal';
import { ModPerfBadge, ModPerfSummaryCard } from './ModPerfIndicator';

export type ModHealthSupportLevel = 'full' | 'experimental' | 'baseline';
export type ModHealthSeverity = 'error' | 'warning' | 'info';

export interface ModHealthIssue {
  severity: ModHealthSeverity;
  code: string;
  message: string;
  filePath: string | null;
  line: number | null;
}

export interface ModHealthControl {
  kind: 'key_toggle' | 'menu_toggle' | 'present' | 'shape';
  name: string;
  key: string | null;
  back: string | null;
  values: string[];
  defaultValue: string | null;
}

export type ModHealthAssetCategory =
  'referenced' | 'inactive_only' | 'orphan' | 'external_reference';

export interface ModHealthAssetEntry {
  category: ModHealthAssetCategory;
  relativePath: string;
  sizeBytes: number;
  sourceFiles: string[];
  assetRole?: string | null;
}

export interface ModPerfProfileData {
  tier: ModPerfTier;
  estVramBytes: number;
  meshBufferBytes: number;
  textureCount: number;
  largeTextureCount: number;
  missingMipmapCount: number;
  peakTextureDim: number;
  iniHookCount: number;
  canOptimizeTextures: boolean;
  recommendedMaxDim: number | null;
  estSavableVramBytes: number;
}

export interface ModHealthPanelData {
  supportLevel: ModHealthSupportLevel;
  issues: ModHealthIssue[];
  assets: {
    referenced: number;
    inactiveOnly: number;
    orphan: number;
    externalReference: number;
  };
  assetEntries: ModHealthAssetEntry[];
  controls: ModHealthControl[];
  perfProfile?: ModPerfProfileData | null;
}

interface ModHealthSectionProps {
  report: ModHealthPanelData | null | undefined;
  isLoading: boolean;
  errorMessage?: string | null;
  gameId?: string | null;
  folderPath?: string | null;
  modsRoot?: string | null;
  onRecheck: () => void;
  onOpenIssueFile?: (filePath: string) => void;
}

const REPAIRABLE_ISSUE_CODES = new Set([
  'condition_unbalanced',
  'condition_order',
  'ini_syntax_error',
]);

function toModsRelativeFolder(
  modsRoot: string | null | undefined,
  folderPath: string | null | undefined,
): string | null {
  if (!modsRoot || !folderPath) return null;
  const normRoot = modsRoot.replace(/\\/g, '/').replace(/\/+$/, '');
  const normFolder = folderPath.replace(/\\/g, '/').replace(/\/+$/, '');
  if (!normFolder.toLowerCase().startsWith(`${normRoot.toLowerCase()}/`)) return null;
  return normFolder.slice(normRoot.length + 1) || null;
}

function buildLogicCompareEntries(controls: ModHealthControl[]): LogicCompareEntry[] {
  return controls
    .filter((c) => c.kind === 'key_toggle' || c.kind === 'menu_toggle')
    .map((ctrl) => {
      const ident = ctrl.name.replace(/[^A-Za-z0-9_]/g, '_') || 'Toggle';
      const origLines = [`[${ctrl.name}]`];
      if (ctrl.key) origLines.push(`key = ${ctrl.key}`);
      if (ctrl.back) origLines.push(`back = ${ctrl.back}`);
      if (ctrl.values.length > 0) origLines.push(`values = ${ctrl.values.join(', ')}`);

      const genLines = [`[CommandListCycle${ident}]`, `$ks_step_${ident} = $ks_step_${ident} + 1`];
      if (ctrl.values.length > 0) {
        genLines.push(`if $ks_step_${ident} >= ${ctrl.values.length}`);
        genLines.push(`  $ks_step_${ident} = 0`);
        genLines.push('endif');
        ctrl.values.forEach((v, i) => {
          genLines.push(`${i === 0 ? 'if' : 'elif'} $ks_step_${ident} == ${i}`);
          genLines.push(`  ; apply ${v}`);
        });
        genLines.push('endif');
      }
      return {
        title: `${ctrl.name}${ctrl.key ? ` (${ctrl.key})` : ''}`,
        originalIni: origLines.join('\n'),
        generatedIni: genLines.join('\n'),
      };
    });
}

function toModsRelativeIniPath(
  modsRoot: string | null | undefined,
  folderPath: string | null | undefined,
  issueFilePath: string | null | undefined,
): string | null {
  if (!modsRoot || !folderPath || !issueFilePath) return null;
  const normRoot = modsRoot.replace(/\\/g, '/').replace(/\/+$/, '');
  const normFolder = folderPath.replace(/\\/g, '/').replace(/\/+$/, '');
  if (!normFolder.toLowerCase().startsWith(`${normRoot.toLowerCase()}/`)) return null;
  const relFolder = normFolder.slice(normRoot.length + 1);
  const relFile = issueFilePath.replace(/\\/g, '/').replace(/^\/+/, '');
  return relFolder ? `${relFolder}/${relFile}` : relFile;
}

type DetailTab = 'issues' | 'assets';

function issueClass(severity: ModHealthSeverity): string {
  if (severity === 'error') return 'text-error';
  if (severity === 'warning') return 'text-warning';
  return 'text-info';
}

export default function ModHealthSection({
  report,
  isLoading,
  errorMessage,
  gameId,
  folderPath,
  modsRoot,
  onRecheck,
  onOpenIssueFile,
}: ModHealthSectionProps) {
  const { t } = useTranslation(['preview', 'settings']);
  const queryClient = useQueryClient();
  const addToast = useToastStore((state) => state.addToast);
  const invalidateDiagnostics = () => {
    if (!gameId) return Promise.resolve();
    return publishQueryInvalidations(
      queryClient,
      [
        ['workspaceModDiagnostics', gameId],
        ['runtimeLibraryStatus', gameId],
      ],
      'active',
    );
  };
  const [detailsOpen, setDetailsOpen] = useState(false);
  const [optimizeOpen, setOptimizeOpen] = useState(false);
  const [mergeOpen, setMergeOpen] = useState(false);
  const [compareOpen, setCompareOpen] = useState(false);
  const [activeTab, setActiveTab] = useState<DetailTab>('issues');
  const relativeModFolder = useMemo(
    () => toModsRelativeFolder(modsRoot, folderPath),
    [modsRoot, folderPath],
  );
  const logicCompareEntries = useMemo(
    () => (report ? buildLogicCompareEntries(report.controls) : []),
    [report],
  );
  const [busyFixKey, setBusyFixKey] = useState<string | null>(null);
  const [renamePreview, setRenamePreview] = useState<{
    filePath: string;
    data: NamespaceRenamePreviewDto;
  } | null>(null);
  const [repairPreview, setRepairPreview] = useState<{
    filePath: string;
    data: IniRepairPreviewDto;
  } | null>(null);
  const contextGenerationRef = useRef(0);

  useEffect(() => {
    contextGenerationRef.current += 1;
    setRenamePreview(null);
    setRepairPreview(null);
    setDetailsOpen(false);
    setOptimizeOpen(false);
    setMergeOpen(false);
    setCompareOpen(false);
    setBusyFixKey(null);
  }, [gameId, folderPath]);

  const runFix = async (key: string, task: (isStale: () => boolean) => Promise<void>) => {
    const generation = contextGenerationRef.current;
    const isStale = () => contextGenerationRef.current !== generation;
    setBusyFixKey(key);
    try {
      await task(isStale);
    } catch (error) {
      if (!isStale()) addToast('error', formatAppError(error));
    } finally {
      if (!isStale()) setBusyFixKey(null);
    }
  };

  const handlePreviewRename = (relIniPath: string) => {
    if (!gameId) return;
    return runFix(`rename:${relIniPath}`, async (isStale) => {
      const data = await commands.previewRenameModNamespace(gameId, relIniPath, null);
      if (isStale()) return;
      setRepairPreview(null);
      setRenamePreview({ filePath: relIniPath, data });
    });
  };

  const handleApplyRename = () => {
    if (!gameId || !renamePreview) return;
    return runFix(`apply-rename:${renamePreview.filePath}`, async (isStale) => {
      const result = await commands.applyRenameModNamespace(
        gameId,
        renamePreview.filePath,
        renamePreview.data.new_namespace,
      );
      if (isStale()) return;
      addToast(
        'success',
        t('settings:maintenance.mod_diagnostics.rename_namespace_done', {
          old: result.old_namespace,
          new: result.new_namespace,
          count: result.modified_files.length,
        }),
      );
      setRenamePreview(null);
      onRecheck();
      void invalidateDiagnostics();
    });
  };

  const handlePreviewRepair = (relIniPath: string) => {
    if (!gameId) return;
    return runFix(`repair:${relIniPath}`, async (isStale) => {
      const data = await commands.previewSafeIniRepair(gameId, relIniPath);
      if (isStale()) return;
      if (data.fix_count === 0 && !data.has_backup) {
        addToast('info', t('settings:maintenance.mod_diagnostics.repair_ini_none'));
        return;
      }
      setRenamePreview(null);
      setRepairPreview({ filePath: relIniPath, data });
    });
  };

  const handleApplyRepair = () => {
    if (!gameId || !repairPreview) return;
    return runFix(`apply-repair:${repairPreview.filePath}`, async (isStale) => {
      const result = await commands.applySafeIniRepair(gameId, repairPreview.filePath);
      if (isStale()) return;
      addToast(
        'success',
        t('settings:maintenance.mod_diagnostics.repair_ini_done', {
          path: result.relative_path,
          count: result.fix_count,
        }),
      );
      setRepairPreview(null);
      onRecheck();
      void invalidateDiagnostics();
    });
  };

  const handleRestoreRepair = () => {
    if (!gameId || !repairPreview) return;
    return runFix(`restore-repair:${repairPreview.filePath}`, async (isStale) => {
      const restored = await commands.restoreSafeIniRepair(gameId, repairPreview.filePath);
      if (isStale()) return;
      addToast(
        'success',
        t('settings:maintenance.mod_diagnostics.restore_backup_done', { path: restored }),
      );
      setRepairPreview(null);
      onRecheck();
      void invalidateDiagnostics();
    });
  };

  const handleMoveBundledLibrary = (relIniPath: string) => {
    if (!gameId) return;
    return runFix(`move:${relIniPath}`, async (isStale) => {
      const result = await commands.moveBundledLibraryToBufferValues(gameId, relIniPath);
      if (isStale()) return;
      addToast(
        'success',
        t('settings:maintenance.mod_diagnostics.moved_to_buffer_values', {
          files: result.moved_files.join(', '),
        }),
      );
      onRecheck();
      void invalidateDiagnostics();
    });
  };
  const errorCount = useMemo(
    () => report?.issues.filter((issue) => issue.severity === 'error').length ?? 0,
    [report],
  );
  const warningCount = useMemo(
    () => report?.issues.filter((issue) => issue.severity === 'warning').length ?? 0,
    [report],
  );
  const infoCount = useMemo(
    () => report?.issues.filter((issue) => issue.severity === 'info').length ?? 0,
    [report],
  );
  const hasBlockingIssues = errorCount > 0 || warningCount > 0;
  const hasAnyFindings = hasBlockingIssues || infoCount > 0;
  const HealthIcon = hasBlockingIssues ? ShieldAlert : ShieldCheck;
  const perf = report?.perfProfile ?? null;
  const canOpenOptimize = Boolean(perf && perf.canOptimizeTextures && gameId && folderPath);
  const showQuickOptimize = Boolean(canOpenOptimize && perf && perf.tier !== 'light');

  if (!report && !isLoading && !errorMessage) return null;

  const singleIssue = report && report.issues.length === 1 ? report.issues[0] : null;
  const singleIssueRelIni =
    singleIssue && gameId && singleIssue.filePath?.toLowerCase().endsWith('.ini')
      ? toModsRelativeIniPath(modsRoot, folderPath, singleIssue.filePath)
      : null;
  const singleCanMove = Boolean(
    singleIssueRelIni &&
    singleIssue?.code === 'library_bundled_in_mod' &&
    !singleIssueRelIni.toLowerCase().startsWith('buffervalues/'),
  );
  const singleCanRename = Boolean(
    singleIssueRelIni && singleIssue?.code === 'duplicate_mod_namespace',
  );
  const singleCanRepair = Boolean(
    singleIssueRelIni && singleIssue && REPAIRABLE_ISSUE_CODES.has(singleIssue.code),
  );
  const totalAssets = report
    ? report.assets.referenced + report.assets.inactiveOnly + report.assets.orphan
    : 0;
  const showAssetsTab = Boolean(
    report && (totalAssets > 0 || report.assets.externalReference > 0 || perf),
  );
  const effectiveTab: DetailTab = activeTab === 'assets' && !showAssetsTab ? 'issues' : activeTab;
  const firstIssue = report?.issues[0] ?? null;
  const firstIssueCodeKey = firstIssue
    ? resolveModHealthIssueTranslationCode(firstIssue.code)
    : null;
  const firstIssueSummary = firstIssue
    ? firstIssueCodeKey
      ? t(`mod_health.issue_codes.${firstIssueCodeKey}`, { defaultValue: firstIssue.message })
      : firstIssue.message
    : '';
  const extraIssueCount = report ? Math.max(report.issues.length - 1, 0) : 0;

  return (
    <section className="mb-3 space-y-2 border-t border-base-content/8 pt-3">
      <div className="flex min-h-6 items-center gap-2">
        <HealthIcon
          size={14}
          className={
            errorCount > 0
              ? 'text-error'
              : warningCount > 0
                ? 'text-warning'
                : infoCount > 0
                  ? 'text-info'
                  : 'text-success'
          }
          aria-hidden="true"
        />
        <h3 className="text-xs font-semibold text-base-content/80">{t('mod_health.title')}</h3>
        <div className="ml-auto flex items-center gap-1">
          {logicCompareEntries.length > 0 && (
            <button
              className="btn btn-ghost btn-xs btn-square h-6 min-h-6 w-6"
              type="button"
              onClick={() => setCompareOpen(true)}
              aria-label={t('keybind_preview.trigger_tooltip', 'Preview keybinds')}
              title={t('keybind_preview.trigger_tooltip', 'Preview keybinds')}
            >
              <Columns2 size={12} />
            </button>
          )}
          {gameId && relativeModFolder && (
            <button
              className="btn btn-ghost btn-xs btn-square h-6 min-h-6 w-6"
              type="button"
              onClick={() => setMergeOpen(true)}
              aria-label={t('ini_merge.trigger_tooltip', 'Combine INI files')}
              title={t('ini_merge.trigger_tooltip', 'Combine INI files')}
            >
              <GitMerge size={12} />
            </button>
          )}
          <button
            className="btn btn-ghost btn-xs btn-square h-6 min-h-6 w-6"
            type="button"
            onClick={onRecheck}
            disabled={isLoading}
            aria-label={t('mod_health.recheck')}
            title={t('mod_health.recheck')}
          >
            <RefreshCw size={12} />
          </button>
        </div>
      </div>

      {isLoading ? (
        <p className="text-xs text-base-content/60">{t('mod_health.loading')}</p>
      ) : errorMessage ? (
        <p className="truncate text-xs text-error" title={errorMessage}>
          {t('mod_health.error', { error: errorMessage })}
        </p>
      ) : report ? (
        <div className="space-y-2">
          {/* Card 1: Perf tier (left) + file count & secondary Optimize (right) */}
          <div className="flex flex-nowrap items-center justify-between gap-2 rounded-xl border border-base-content/10 bg-base-200/30 px-3 py-2">
            {perf && (
              <button
                type="button"
                onClick={() => {
                  setActiveTab(showAssetsTab ? 'assets' : 'issues');
                  setDetailsOpen(true);
                }}
                className="flex min-w-0 shrink-0 items-center text-left transition-opacity hover:opacity-85"
              >
                <ModPerfBadge perf={perf} showOptimize={false} onOptimize={() => undefined} />
              </button>
            )}
            <div
              className={`flex shrink-0 items-center gap-2 ${perf ? 'ml-auto' : 'w-full justify-between'}`}
            >
              <button
                type="button"
                onClick={() => {
                  setActiveTab(showAssetsTab ? 'assets' : 'issues');
                  setDetailsOpen(true);
                }}
                className="flex shrink-0 items-center gap-1.5 text-left transition-opacity hover:opacity-85"
              >
                <Layers size={13} className="shrink-0 text-base-content/50" aria-hidden="true" />
                <span className="shrink-0 text-xs font-semibold tabular-nums text-base-content/90">
                  {t('preview:mod_health.asset_count', {
                    count: totalAssets,
                    defaultValue: totalAssets === 1 ? '{{count}} file' : '{{count}} files',
                  })}
                </span>
              </button>
              {showQuickOptimize && perf ? (
                <button
                  type="button"
                  className="btn btn-xs btn-secondary h-6 min-h-6 shrink-0 gap-1 rounded-md px-2 text-[11px] font-medium"
                  onClick={() => setOptimizeOpen(true)}
                >
                  <Sparkles size={11} aria-hidden="true" />
                  {t('mod_health.perf.optimize_btn')}
                </button>
              ) : (
                <ChevronRight
                  size={13}
                  className="shrink-0 text-base-content/35"
                  aria-hidden="true"
                />
              )}
            </div>
          </div>

          {/* Card 2: Separate clickable Issues summary */}
          <div
            className={`rounded-xl border px-3 py-2 transition-colors ${
              errorCount > 0
                ? 'border-error/25 bg-error/[0.06] hover:bg-error/[0.09]'
                : warningCount > 0
                  ? 'border-warning/25 bg-warning/[0.05] hover:bg-warning/[0.08]'
                  : 'border-base-content/10 bg-base-200/30 hover:bg-base-200/50'
            }`}
          >
            <button
              type="button"
              onClick={() => {
                setActiveTab('issues');
                setDetailsOpen(true);
              }}
              className="flex w-full items-center justify-between gap-2 text-left text-xs"
            >
              {!hasAnyFindings || !firstIssue ? (
                <span className="flex items-center gap-2 font-medium text-success">
                  <span
                    className="h-1.5 w-1.5 shrink-0 rounded-full bg-success"
                    aria-hidden="true"
                  />
                  {t('mod_health.no_issues')}
                </span>
              ) : (
                <span className="flex min-w-0 flex-1 items-center gap-2">
                  <span
                    className={`h-1.5 w-1.5 shrink-0 rounded-full ${
                      errorCount > 0 ? 'bg-error' : warningCount > 0 ? 'bg-warning' : 'bg-info'
                    }`}
                    aria-hidden="true"
                  />
                  <span className="min-w-0 flex-1 truncate">
                    <span
                      className={`font-semibold tabular-nums ${
                        errorCount > 0
                          ? 'text-error'
                          : warningCount > 0
                            ? 'text-warning'
                            : 'text-info'
                      }`}
                    >
                      {t('preview:mod_health.issue_count_prefix', {
                        count: report.issues.length,
                        defaultValue:
                          report.issues.length === 1 ? '{{count}} issue:' : '{{count}} issues:',
                      })}{' '}
                    </span>
                    <span className="text-base-content/85" title={firstIssue.message}>
                      {firstIssueSummary}
                    </span>
                  </span>
                  {extraIssueCount > 0 && (
                    <span className="badge badge-ghost badge-xs shrink-0 font-normal tabular-nums text-base-content/60">
                      {t('preview:mod_health.more_issues', {
                        count: extraIssueCount,
                        defaultValue: '+{{count}} more',
                      })}
                    </span>
                  )}
                </span>
              )}
              <ChevronRight
                size={13}
                className="shrink-0 text-base-content/35"
                aria-hidden="true"
              />
            </button>

            {singleIssue &&
              (singleCanMove || singleCanRename || singleCanRepair) &&
              singleIssueRelIni && (
                <div className="mt-1.5 flex flex-wrap items-center justify-end gap-1.5">
                  {singleCanMove && (
                    <button
                      type="button"
                      className="btn btn-primary btn-xs"
                      disabled={busyFixKey === `move:${singleIssueRelIni}`}
                      onClick={() => void handleMoveBundledLibrary(singleIssueRelIni)}
                    >
                      {t('settings:diagnostics.actions.fix', 'Fix')}
                    </button>
                  )}
                  {singleCanRename && (
                    <button
                      type="button"
                      className="btn btn-primary btn-xs"
                      disabled={busyFixKey === `rename:${singleIssueRelIni}`}
                      onClick={() => {
                        setActiveTab('issues');
                        setDetailsOpen(true);
                        void handlePreviewRename(singleIssueRelIni);
                      }}
                    >
                      {t('settings:diagnostics.actions.fix', 'Fix')}
                    </button>
                  )}
                  {singleCanRepair && (
                    <button
                      type="button"
                      className="btn btn-primary btn-xs"
                      disabled={busyFixKey === `repair:${singleIssueRelIni}`}
                      onClick={() => {
                        setActiveTab('issues');
                        setDetailsOpen(true);
                        void handlePreviewRepair(singleIssueRelIni);
                      }}
                    >
                      {t('settings:diagnostics.actions.fix', 'Fix')}
                    </button>
                  )}
                </div>
              )}
          </div>
        </div>
      ) : null}

      {detailsOpen && report && (
        <dialog
          open
          className="modal modal-bottom sm:modal-middle"
          onClose={() => setDetailsOpen(false)}
        >
          <div className="modal-box max-h-[calc(100dvh-1.5rem)] w-[calc(100%-1.5rem)] max-w-2xl overflow-y-auto border border-base-content/10 bg-base-100 shadow-none">
            <div className="mb-4 flex items-center justify-between gap-3">
              <h4 className="text-lg font-semibold">{t('mod_health.details_title')}</h4>
              <button
                className="btn btn-ghost btn-sm"
                type="button"
                onClick={() => setDetailsOpen(false)}
              >
                {t('actions.close')}
              </button>
            </div>
            {(() => {
              const tabs: DetailTab[] = showAssetsTab ? ['issues', 'assets'] : ['issues'];
              return (
                <div role="tablist" className="tabs tabs-bordered">
                  {tabs.map((tab) => (
                    <button
                      key={tab}
                      role="tab"
                      type="button"
                      className={`tab ${effectiveTab === tab ? 'tab-active' : ''}`}
                      aria-selected={effectiveTab === tab}
                      onClick={() => setActiveTab(tab)}
                    >
                      {t(`mod_health.tabs.${tab}`)}
                    </button>
                  ))}
                </div>
              );
            })()}

            {effectiveTab === 'issues' && (
              <div className="mt-4 space-y-3">
                <IniQuickFixPreview
                  renamePreview={renamePreview}
                  repairPreview={repairPreview}
                  busyKeys={busyFixKey ? new Set([busyFixKey]) : new Set()}
                  onCancelRename={() => setRenamePreview(null)}
                  onApplyRename={() => void handleApplyRename()}
                  onCancelRepair={() => setRepairPreview(null)}
                  onApplyRepair={() => void handleApplyRepair()}
                  onRestoreRepair={() => void handleRestoreRepair()}
                />

                {report.issues.length === 0 ? (
                  <p className="text-sm text-base-content/60">{t('mod_health.no_issues')}</p>
                ) : (
                  report.issues.map((issue) => {
                    const codeKey = resolveModHealthIssueTranslationCode(issue.code);
                    const relIniPath =
                      gameId && issue.filePath?.toLowerCase().endsWith('.ini')
                        ? toModsRelativeIniPath(modsRoot, folderPath, issue.filePath)
                        : null;
                    const canRenameNs = Boolean(
                      relIniPath && issue.code === 'duplicate_mod_namespace',
                    );
                    const canRepairIni = Boolean(
                      relIniPath && REPAIRABLE_ISSUE_CODES.has(issue.code),
                    );
                    const canMoveBundled = Boolean(
                      relIniPath &&
                      issue.code === 'library_bundled_in_mod' &&
                      !relIniPath.toLowerCase().startsWith('buffervalues/'),
                    );
                    return (
                      <article
                        key={`${issue.code}:${issue.filePath ?? ''}:${issue.line ?? 0}:${issue.message}`}
                        className="rounded-lg bg-base-200/60 p-3"
                      >
                        <div className="mb-1 flex items-center gap-2">
                          <span
                            className="badge badge-xs badge-outline"
                            title={issue.code}
                            data-issue-code={issue.code}
                          >
                            {codeKey ? t(`mod_health.issue_codes.${codeKey}`) : issue.code}
                          </span>
                        </div>
                        <p className={`text-sm font-medium ${issueClass(issue.severity)}`}>
                          {issue.message}
                        </p>
                        {issue.filePath && (
                          <div className="mt-1 flex flex-wrap items-center justify-between gap-2 text-xs text-base-content/60">
                            <span>
                              {issue.filePath}
                              {issue.line === null ? '' : `:${issue.line}`}
                            </span>
                            <div className="flex shrink-0 items-center gap-2">
                              {canMoveBundled && relIniPath && (
                                <button
                                  type="button"
                                  className="btn btn-outline btn-xs"
                                  disabled={busyFixKey === `move:${relIniPath}`}
                                  onClick={() => void handleMoveBundledLibrary(relIniPath)}
                                >
                                  {t('settings:maintenance.mod_diagnostics.move_to_buffer_values')}
                                </button>
                              )}
                              {canRenameNs && relIniPath && (
                                <button
                                  type="button"
                                  className="btn btn-outline btn-xs"
                                  disabled={busyFixKey === `rename:${relIniPath}`}
                                  onClick={() => void handlePreviewRename(relIniPath)}
                                >
                                  {t('settings:maintenance.mod_diagnostics.rename_namespace')}
                                </button>
                              )}
                              {canRepairIni && relIniPath && (
                                <button
                                  type="button"
                                  className="btn btn-outline btn-xs"
                                  disabled={busyFixKey === `repair:${relIniPath}`}
                                  onClick={() => void handlePreviewRepair(relIniPath)}
                                >
                                  {t('settings:maintenance.mod_diagnostics.repair_ini')}
                                </button>
                              )}
                              {issue.filePath.toLowerCase().endsWith('.ini') && onOpenIssueFile && (
                                <button
                                  type="button"
                                  className="link link-primary shrink-0"
                                  onClick={() => onOpenIssueFile(issue.filePath!)}
                                >
                                  {t('mod_health.open_ini')}
                                </button>
                              )}
                            </div>
                          </div>
                        )}
                      </article>
                    );
                  })
                )}
              </div>
            )}

            {effectiveTab === 'assets' && (
              <div className="mt-4 space-y-4">
                {perf && (
                  <ModPerfSummaryCard
                    perf={perf}
                    canOptimize={canOpenOptimize}
                    onOptimize={() => {
                      setDetailsOpen(false);
                      setOptimizeOpen(true);
                    }}
                  />
                )}
                <dl className="grid grid-cols-2 gap-3 text-sm">
                  <div>
                    <dt className="text-base-content/60">{t('mod_health.assets.referenced')}</dt>
                    <dd>{report.assets.referenced}</dd>
                  </div>
                  <div>
                    <dt className="text-base-content/60">{t('mod_health.assets.inactive_only')}</dt>
                    <dd>{report.assets.inactiveOnly}</dd>
                  </div>
                  <div>
                    <dt className="text-base-content/60">{t('mod_health.assets.orphan')}</dt>
                    <dd>{report.assets.orphan}</dd>
                  </div>
                  <div>
                    <dt className="text-base-content/60">
                      {t('mod_health.assets.external_reference')}
                    </dt>
                    <dd>{report.assets.externalReference}</dd>
                  </div>
                </dl>
                {report.assetEntries.length > 0 && (
                  <ul className="max-h-64 space-y-2 overflow-y-auto text-sm">
                    {report.assetEntries.map((asset) => (
                      <li
                        key={`${asset.category}:${asset.relativePath}`}
                        className="rounded-lg bg-base-200/60 p-3"
                      >
                        <div className="flex items-center justify-between gap-3">
                          <span className="truncate">{asset.relativePath}</span>
                          <div className="flex shrink-0 items-center gap-1.5">
                            {asset.assetRole && (
                              <span
                                className="badge badge-outline badge-xs text-base-content/75"
                                title={asset.assetRole}
                              >
                                {t(`mod_health.asset_roles.${asset.assetRole}`, {
                                  defaultValue: asset.assetRole,
                                })}
                              </span>
                            )}
                            <span className="badge badge-ghost badge-sm">
                              {t(`mod_health.assets.${asset.category}`)}
                            </span>
                          </div>
                        </div>
                        {asset.sourceFiles.length > 0 && (
                          <p className="mt-1 truncate text-xs text-base-content/60">
                            {asset.sourceFiles.join(', ')}
                          </p>
                        )}
                      </li>
                    ))}
                  </ul>
                )}
              </div>
            )}
          </div>
          <form method="dialog" className="modal-backdrop">
            <button type="submit" onClick={() => setDetailsOpen(false)}>
              {t('actions.close')}
            </button>
          </form>
        </dialog>
      )}

      {optimizeOpen && gameId && folderPath && (
        <TextureToolsModal
          open={optimizeOpen}
          gameId={gameId}
          targetPath={folderPath}
          initialMaxDim={perf?.recommendedMaxDim ?? 2048}
          autoScan
          onChanged={onRecheck}
          onClose={() => setOptimizeOpen(false)}
        />
      )}

      {mergeOpen && gameId && relativeModFolder && (
        <MultiIniMergeModal
          open={mergeOpen}
          gameId={gameId}
          relativeModFolder={relativeModFolder}
          onApplied={() => {
            invalidateDiagnostics();
            onRecheck();
          }}
          onClose={() => setMergeOpen(false)}
        />
      )}

      {compareOpen && (
        <LogicCompareModal
          open={compareOpen}
          entries={logicCompareEntries}
          onClose={() => setCompareOpen(false)}
        />
      )}
    </section>
  );
}
