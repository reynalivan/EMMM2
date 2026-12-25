import type { Ref } from 'react';
import { useTranslation } from 'react-i18next';
import { Clock } from 'lucide-react';
import DuplicateReport, {
  type DuplicateReportActionState,
  type DuplicateReportHandle,
} from './DuplicateReport';
import { useDedupScanStore } from '../stores/useDedupScanStore';
import {
  parseDedupStage,
  type DedupScanProgress,
  type DedupScanStage,
} from '../utils/dedupProgress';
import type { DupTabCounts } from '../utils/resolutionRequests';

export interface DedupFeatureProps extends DedupScanProgress {
  activeFilter?: 'all' | 'high' | 'medium' | 'low';
  onFilterChange?: (tab: 'all' | 'high' | 'medium' | 'low') => void;
  tabCounts?: DupTabCounts | null;
  gameId: string;
  reportRef?: Ref<DuplicateReportHandle>;
  onReportActionStateChange?: (state: DuplicateReportActionState) => void;
  onTabCountsChange?: (counts: DupTabCounts) => void;
}

const SCAN_STAGES: { id: DedupScanStage; labelKey: string }[] = [
  { id: 'walk', labelKey: 'scanner:dedup.stage_walk' },
  { id: 'hash', labelKey: 'scanner:dedup.stage_hash' },
  { id: 'group', labelKey: 'scanner:dedup.stage_group' },
];

// ponytail: presentational only. The scan state lives in the page that owns the
// start/stop buttons, so there is nothing to mirror back up through a ref.
export default function DedupFeature({
  activeFilter,
  onFilterChange,
  tabCounts,
  isScanning,
  totalFolders,
  scannedFolders,
  currentFolder,
  error,
  gameId,
  reportRef,
  onReportActionStateChange,
  onTabCountsChange,
}: DedupFeatureProps) {
  const { t } = useTranslation();
  const lastDurationMs = useDedupScanStore((s) => s.lastDurationMs);
  const parsedStage = parseDedupStage(currentFolder);
  const activeStageIndex = parsedStage.stage
    ? SCAN_STAGES.findIndex((step) => step.id === parsedStage.stage)
    : -1;

  return (
    <div className="flex flex-col gap-6">
      {error && (
        <div className="alert alert-error" role="alert">
          <span>{error}</span>
        </div>
      )}

      {/* Progress Overlay / Indicator */}
      {isScanning && (
        <div className="workspace-surface p-5">
          <div className="flex flex-wrap items-center justify-between gap-2 text-sm mb-3">
            <span className="font-bold text-primary flex items-center gap-2">
              <span
                className="inline-flex h-2.5 w-2.5 rounded-full bg-primary"
                aria-hidden="true"
              />
              {t('scanner:dedup.analyzing')}
            </span>
            <div className="flex items-center gap-1.5 flex-wrap">
              {SCAN_STAGES.map((step, index) => {
                const isActive = index === activeStageIndex;
                const isDone = activeStageIndex > index;
                return (
                  <span
                    key={step.id}
                    className={`badge badge-xs ${
                      isActive
                        ? 'badge-primary'
                        : isDone
                          ? 'badge-success badge-soft'
                          : 'badge-ghost opacity-50'
                    }`}
                  >
                    {t(step.labelKey)}
                  </span>
                );
              })}
              <span className="font-mono text-base-content/60 font-medium ml-2">
                {t('scanner:dedup.progress', { scanned: scannedFolders, total: totalFolders })}
              </span>
            </div>
          </div>
          <progress
            className="progress progress-primary h-4 w-full"
            value={scannedFolders}
            max={Math.max(1, totalFolders)}
          />
          {parsedStage.label && (
            <div className="mt-3 text-[10px] sm:text-xs font-mono truncate text-base-content/40 bg-base-300/30 px-2 py-1 rounded">
              {t('scanner:dedup.current', { folder: parsedStage.label })}
            </div>
          )}
        </div>
      )}

      {!isScanning && lastDurationMs !== null && (
        <div className="flex justify-end -mb-3">
          <span className="badge badge-xs badge-ghost gap-1 text-base-content/60">
            <Clock className="w-3 h-3" />
            {t('scanner:dedup.completed_duration', {
              seconds: (lastDurationMs / 1000).toFixed(1),
            })}
          </span>
        </div>
      )}

      {/* Duplicate Report Component renders below */}
      {!isScanning && (
        <DuplicateReport
          ref={reportRef}
          activeFilter={activeFilter}
          onFilterChange={onFilterChange}
          tabCounts={tabCounts}
          gameId={gameId}
          showApplyAction={!reportRef}
          onActionStateChange={onReportActionStateChange}
          onTabCountsChange={onTabCountsChange}
        />
      )}
    </div>
  );
}
