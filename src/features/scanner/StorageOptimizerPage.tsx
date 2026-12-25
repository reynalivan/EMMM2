import { useCallback, useRef, useState } from 'react';
import { Archive, Copy, EyeOff, Play, Sparkles, StopCircle, Trash2 } from 'lucide-react';
import { useActiveGame } from '@/entities/game';
import { useCancelDedupScan, useIgnoredPairs, useStartDedupScan } from './hooks/useDedup';
import DedupFeature from './components/DedupFeature';
import { OptimizePanel } from './components/OptimizePanel';
import { ColdStoragePanel } from './components/ColdStoragePanel';
import { CleanupPanel } from './components/CleanupPanel';
import {
  DuplicateReportApplyButton,
  type DuplicateReportActionState,
  type DuplicateReportHandle,
} from './components/DuplicateReport';
import { IgnoredPairsModal } from './components/IgnoredPairsModal';
import { useTranslation } from 'react-i18next';
import { IDLE_DEDUP_SCAN_PROGRESS, type DedupScanProgress } from './utils/dedupProgress';
import { useDedupScanStore } from './stores/useDedupScanStore';
import type { DupTabCounts } from './utils/resolutionRequests';
import {
  WorkspaceContextBar,
  WorkspacePageContent,
  WorkspacePageFrame,
} from '@/shared/ui/components/layout/WorkspacePageFrame';
import { LiquidSurface } from '@/shared/ui/liquid';

type OptimizerView = 'duplicates' | 'optimize' | 'archive' | 'cleanup';

export default function StorageOptimizerPage() {
  const { t } = useTranslation(['scanner']);
  const { activeGame } = useActiveGame();
  const startScan = useStartDedupScan();
  const cancelScan = useCancelDedupScan();
  const scanGameId = useDedupScanStore((state) => state.gameId);
  const storedProgress = useDedupScanStore((state) => state.progress);
  const [showIgnoredModal, setShowIgnoredModal] = useState(false);
  const [optimizerView, setOptimizerView] = useState<OptimizerView>('duplicates');
  const [activeTab, setActiveTab] = useState<'all' | 'high' | 'medium' | 'low'>('all');
  const [tabCounts, setTabCounts] = useState<DupTabCounts | null>(null);
  const duplicateReportRef = useRef<DuplicateReportHandle>(null);
  const [duplicateActionState, setDuplicateActionState] = useState<DuplicateReportActionState>({
    selectionCount: 0,
    isApplying: false,
  });

  const { data: ignoredPairs } = useIgnoredPairs(activeGame?.id || '');
  const activeGameId = activeGame?.id ?? null;
  const progress: DedupScanProgress =
    scanGameId === activeGameId ? storedProgress : IDLE_DEDUP_SCAN_PROGRESS;
  const isScanning = storedProgress.isScanning;

  const effectiveDuplicateActionState = isScanning
    ? { selectionCount: 0, isApplying: false }
    : duplicateActionState;

  const handleDuplicateActionStateChange = useCallback((next: DuplicateReportActionState) => {
    setDuplicateActionState((current) =>
      current.selectionCount === next.selectionCount && current.isApplying === next.isApplying
        ? current
        : next,
    );
  }, []);

  const handleStartScan = useCallback(() => {
    if (!activeGame || isScanning) return;
    setDuplicateActionState({ selectionCount: 0, isApplying: false });
    startScan.mutate({ gameId: activeGame.id, modsRoot: activeGame.mod_path });
  }, [activeGame, isScanning, startScan]);

  const handleCancelScan = useCallback(() => {
    if (!scanGameId || !isScanning || cancelScan.isPending) return;
    cancelScan.mutate();
  }, [cancelScan, isScanning, scanGameId]);

  const tabButtonClass = (view: OptimizerView) =>
    `flex min-h-8 items-center gap-1.5 whitespace-nowrap rounded-[calc(var(--radius-box)-0.25rem)] px-3 text-sm font-medium transition-[background-color,color] duration-150 ${
      optimizerView === view
        ? 'bg-base-content/[0.08] text-base-content'
        : 'text-base-content/60 hover:bg-base-content/[0.05] hover:text-base-content'
    }`;

  return (
    <WorkspacePageFrame
      context={
        <WorkspaceContextBar
          description={
            <LiquidSurface
              liquidRole="control"
              className="rounded-[var(--radius-box)]"
              contentClassName="inline-flex gap-1 p-1"
            >
              <button
                type="button"
                className={tabButtonClass('duplicates')}
                aria-pressed={optimizerView === 'duplicates'}
                onClick={() => setOptimizerView('duplicates')}
              >
                <Copy size={14} aria-hidden="true" />
                {t('scanner:optimizer.view_duplicates')}
              </button>
              <button
                type="button"
                className={tabButtonClass('optimize')}
                aria-pressed={optimizerView === 'optimize'}
                onClick={() => setOptimizerView('optimize')}
              >
                <Sparkles size={14} aria-hidden="true" />
                {t('scanner:optimizer.view_optimize')}
              </button>
              <button
                type="button"
                className={tabButtonClass('archive')}
                aria-pressed={optimizerView === 'archive'}
                onClick={() => setOptimizerView('archive')}
              >
                <Archive size={14} aria-hidden="true" />
                {t('scanner:optimizer.view_archive')}
              </button>
              <button
                type="button"
                className={tabButtonClass('cleanup')}
                aria-pressed={optimizerView === 'cleanup'}
                onClick={() => setOptimizerView('cleanup')}
              >
                <Trash2 size={14} aria-hidden="true" />
                {t('scanner:optimizer.view_cleanup')}
              </button>
            </LiquidSurface>
          }
        />
      }
    >
      <WorkspacePageContent>
        {optimizerView === 'optimize' && activeGame ? (
          <OptimizePanel gameId={activeGame.id} modPath={activeGame.mod_path} />
        ) : optimizerView === 'archive' && activeGameId ? (
          <ColdStoragePanel gameId={activeGameId} />
        ) : optimizerView === 'cleanup' && activeGame ? (
          <CleanupPanel gameId={activeGame.id} modPath={activeGame.mod_path} />
        ) : (
          <div className="space-y-4">
            <header className="flex flex-wrap items-start justify-between gap-3">
              <div className="space-y-0.5">
                <h1 className="text-base font-semibold text-base-content">
                  {t('scanner:optimizer.duplicates_title', 'Duplicate mods')}
                </h1>
                <p className="text-xs text-base-content/65">
                  {t(
                    'scanner:optimizer.duplicates_desc',
                    'Find identical or similar mod folders and keep only what you need',
                  )}
                </p>
              </div>
              <div className="flex flex-wrap items-center gap-2">
                {ignoredPairs && ignoredPairs.length > 0 && (
                  <button
                    type="button"
                    className="btn btn-ghost btn-sm gap-1.5 text-base-content/70"
                    onClick={() => setShowIgnoredModal(true)}
                  >
                    <EyeOff size={15} aria-hidden="true" />
                    <span>
                      {t('scanner:optimizer.ignored_button', { count: ignoredPairs.length })}
                    </span>
                  </button>
                )}
                {effectiveDuplicateActionState.selectionCount > 0 && (
                  <DuplicateReportApplyButton
                    selectionCount={effectiveDuplicateActionState.selectionCount}
                    isApplying={effectiveDuplicateActionState.isApplying}
                    onApply={() => duplicateReportRef.current?.requestApply()}
                  />
                )}
                {isScanning ? (
                  <button
                    type="button"
                    className="btn btn-error btn-outline btn-sm gap-2 whitespace-nowrap"
                    onClick={handleCancelScan}
                    disabled={cancelScan.isPending}
                  >
                    <StopCircle size={15} aria-hidden="true" />
                    <span>{t('scanner:optimizer.stop_button')}</span>
                  </button>
                ) : (
                  <button
                    type="button"
                    className="btn btn-primary btn-sm gap-2 whitespace-nowrap transition-[transform,background-color] duration-150 ease-out active:scale-[0.98] motion-reduce:transform-none"
                    onClick={handleStartScan}
                  >
                    <Play size={15} fill="currentColor" aria-hidden="true" />
                    <span>{t('scanner:optimizer.start_button')}</span>
                  </button>
                )}
              </div>
            </header>

            {storedProgress.isScanning &&
              scanGameId &&
              activeGameId &&
              scanGameId !== activeGameId && (
                <div className="alert alert-info text-sm" role="status">
                  <span>{t('scanner:optimizer.other_game_scanning')}</span>
                </div>
              )}

            <DedupFeature
              activeFilter={activeTab}
              onFilterChange={setActiveTab}
              tabCounts={tabCounts}
              gameId={activeGame?.id ?? ''}
              reportRef={duplicateReportRef}
              onReportActionStateChange={handleDuplicateActionStateChange}
              onTabCountsChange={setTabCounts}
              {...progress}
            />
          </div>
        )}
      </WorkspacePageContent>

      {showIgnoredModal && activeGame && (
        <IgnoredPairsModal gameId={activeGame.id} onClose={() => setShowIgnoredModal(false)} />
      )}
    </WorkspacePageFrame>
  );
}
