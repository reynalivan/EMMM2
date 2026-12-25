import { Activity, ArrowDownCircle, CheckCircle2, Pause, Play } from 'lucide-react';
import { useEffect, useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { commands } from '@/shared/api/tauri/bindings';
import { formatBytes } from '@/shared/lib/utils/formatters';
import { toast } from '@/shared/ui/toast';
import type { BrowserDownloadItem } from '../types';
import { resetDownloadSpeedHistory, sampleAggregateDownloadSpeed } from '@/entities/browser';

const BANDWIDTH_PRESETS_BPS: ReadonlyArray<{ labelKey: string; bps: number }> = [
  { labelKey: 'downloads.throttle_unlimited', bps: 0 },
  { labelKey: 'downloads.throttle_2m', bps: 2 * 1024 * 1024 },
  { labelKey: 'downloads.throttle_5m', bps: 5 * 1024 * 1024 },
  { labelKey: 'downloads.throttle_10m', bps: 10 * 1024 * 1024 },
  { labelKey: 'downloads.throttle_25m', bps: 25 * 1024 * 1024 },
];

interface DownloadsSummaryStripProps {
  downloads: ReadonlyArray<BrowserDownloadItem>;
  bandwidthLimitBps?: number;
  onBandwidthLimitChange?: (limitBps: number) => void;
}

/** Compact 3-card activity overview with dual network/disk telemetry and queue controls. */
export function DownloadsSummaryStrip({
  downloads,
  bandwidthLimitBps = 0,
  onBandwidthLimitChange,
}: DownloadsSummaryStripProps) {
  const { t } = useTranslation(['browser']);
  const gradientId = useId();
  const [tickNow, setTickNow] = useState(() => Date.now());
  const [isHidden, setIsHidden] = useState(
    () => typeof document !== 'undefined' && document.hidden,
  );
  const [isSuspended, setIsSuspended] = useState(false);
  const [isUpdatingControls, setIsUpdatingControls] = useState(false);

  useEffect(() => {
    let active = true;
    void commands
      .browserGetDownloadsSuspended()
      .then((value) => {
        if (active) setIsSuspended(value);
      })
      .catch(() => undefined);
    return () => {
      active = false;
    };
  }, []);

  const activeCount = downloads.filter((item) => item.status === 'in_progress').length;
  const queuedCount = downloads.filter((item) => item.status === 'requested').length;
  const pausedCount = downloads.filter((item) => item.status === 'paused').length;
  const readyCount = downloads.filter(
    (item) => item.status === 'finished' && !item.file_missing,
  ).length;
  const importedCount = downloads.filter((item) => item.status === 'imported').length;

  useEffect(() => {
    const handleVisibility = () => {
      const hidden = document.hidden;
      setIsHidden(hidden);
      if (!hidden) {
        resetDownloadSpeedHistory();
        setTickNow(Date.now());
      }
    };
    document.addEventListener('visibilitychange', handleVisibility);
    return () => document.removeEventListener('visibilitychange', handleVisibility);
  }, []);

  useEffect(() => {
    if (activeCount === 0 || isHidden) return;
    const timer = window.setInterval(() => setTickNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [activeCount, isHidden]);

  const { totalBps, totalDiskBps, history, diskHistory } = sampleAggregateDownloadSpeed(
    downloads,
    tickNow,
  );
  const maxBps = Math.max(1, ...history, ...diskHistory);
  const width = 200;
  const height = 28;
  const toPoints = (series: number[]) =>
    series
      .map((value, index) => {
        const x = series.length <= 1 ? width : (index / (series.length - 1)) * width;
        const y = height - Math.min(1, value / maxBps) * (height - 4) - 2;
        return `${x.toFixed(1)},${y.toFixed(1)}`;
      })
      .join(' ');
  const linePath = toPoints(history);
  const diskLinePath = toPoints(diskHistory);
  const areaPath = `0,${height} ${linePath} ${width},${height}`;

  const handleToggleSuspendAll = async () => {
    const nextSuspended = !isSuspended;
    setIsUpdatingControls(true);
    try {
      const applied = await commands.browserSetDownloadsSuspended(nextSuspended);
      setIsSuspended(applied);
    } catch {
      toast.error(t('downloads.feedback.suspend_failed'));
    } finally {
      setIsUpdatingControls(false);
    }
  };

  const handleBandwidthChange = async (nextBps: number) => {
    setIsUpdatingControls(true);
    try {
      const applied = await commands.browserSetDownloadBandwidthLimit(nextBps);
      onBandwidthLimitChange?.(applied);
    } catch {
      toast.error(t('downloads.feedback.throttle_failed'));
    } finally {
      setIsUpdatingControls(false);
    }
  };

  const activeSubparts: string[] = [];
  if (queuedCount > 0) activeSubparts.push(t('downloads.queued_count', { count: queuedCount }));
  if (pausedCount > 0) activeSubparts.push(t('downloads.paused_count', { count: pausedCount }));
  const hasLiveTransfers = activeCount > 0 || queuedCount > 0 || pausedCount > 0;

  return (
    <section aria-label={t('downloads.title')} className="space-y-2.5">
      <div className="grid grid-cols-1 gap-3 md:grid-cols-12">
        <div
          className={`workspace-surface flex flex-col justify-between px-4 py-2.5 md:col-span-6 ${
            hasLiveTransfers ? 'min-h-19' : ''
          }`}
        >
          <span className="flex items-center gap-1.5 text-xs font-medium text-base-content/65">
            <Activity size={13} className="text-primary" aria-hidden />
            {t('downloads.speed')}
          </span>
          <div className="mt-1 flex items-center gap-2">
            {totalBps === 0 && (
              <span className="h-2 w-2 rounded-full bg-success" aria-hidden="true" />
            )}
            <span className="text-xl font-semibold tabular-nums tracking-tight text-base-content">
              {totalBps > 0
                ? t('downloads.speed_rate', { rate: formatBytes(totalBps) })
                : t('downloads.status.ready', 'Ready')}
            </span>
          </div>
          {hasLiveTransfers && (
            <>
              <svg
                viewBox={`0 0 ${width} ${height}`}
                preserveAspectRatio="none"
                className="h-7 w-full overflow-visible"
                aria-hidden="true"
              >
                <defs>
                  <linearGradient id={gradientId} x1="0" y1="0" x2="0" y2="1">
                    <stop offset="0%" stopColor="currentColor" stopOpacity="0.22" />
                    <stop offset="100%" stopColor="currentColor" stopOpacity="0.02" />
                  </linearGradient>
                </defs>
                <polygon points={areaPath} fill={`url(#${gradientId})`} className="text-primary" />
                <polyline
                  fill="none"
                  stroke="currentColor"
                  strokeWidth="1.5"
                  strokeLinecap="round"
                  strokeLinejoin="round"
                  points={linePath}
                  className={totalBps > 0 ? 'text-primary' : 'text-base-content/25'}
                />
                <polyline
                  fill="none"
                  stroke="currentColor"
                  strokeWidth="1.25"
                  strokeDasharray="4 3"
                  strokeLinecap="round"
                  strokeLinejoin="round"
                  points={diskLinePath}
                  className={totalDiskBps > 0 ? 'text-secondary' : 'text-base-content/15'}
                />
              </svg>
              <span className="text-[10px] text-base-content/55 tabular-nums">
                {t('downloads.telemetry_legend', {
                  network: formatBytes(totalBps),
                  disk: formatBytes(totalDiskBps),
                })}
              </span>
            </>
          )}
        </div>

        <div
          className={`workspace-surface flex flex-col justify-between px-4 py-2.5 md:col-span-3 ${
            hasLiveTransfers ? 'min-h-19' : ''
          }`}
        >
          <span className="flex items-center gap-1.5 text-xs font-medium text-base-content/65">
            <ArrowDownCircle
              size={13}
              className={activeCount > 0 ? 'text-info' : 'text-base-content/50'}
              aria-hidden
            />
            {t('downloads.current_transfers')}
          </span>
          <div className="mt-1 flex items-baseline gap-2">
            <span className="text-xl font-semibold tabular-nums text-base-content">
              {activeCount}
            </span>
            <span className="text-xs text-base-content/65">{t('downloads.transfers_active')}</span>
          </div>
          {activeSubparts.length > 0 && (
            <p className="mt-0.5 truncate text-[11px] text-base-content/55">
              {activeSubparts.join(' · ')}
            </p>
          )}
        </div>

        <div
          className={`workspace-surface flex flex-col justify-between px-4 py-2.5 md:col-span-3 ${
            hasLiveTransfers ? 'min-h-19' : ''
          }`}
        >
          <span className="flex items-center gap-1.5 text-xs font-medium text-base-content/65">
            <CheckCircle2
              size={13}
              className={readyCount > 0 ? 'text-success' : 'text-base-content/50'}
              aria-hidden
            />
            {t('downloads.ready_packs')}
          </span>
          <div className="mt-1 flex items-baseline gap-2">
            <span className="text-xl font-semibold tabular-nums text-base-content">
              {readyCount}
            </span>
            <span className="text-xs text-base-content/65">{t('downloads.ready_count')}</span>
          </div>
          {importedCount > 0 && (
            <p className="mt-0.5 truncate text-[11px] text-base-content/55">
              {t('downloads.imported_count', { count: importedCount })}
            </p>
          )}
        </div>
      </div>

      <div className="workspace-surface flex flex-wrap items-center justify-between gap-2 px-3 py-2">
        <label className="flex items-center gap-2 text-xs text-base-content/65">
          <span>{t('downloads.throttle_label')}</span>
          <select
            aria-label={t('downloads.throttle_label')}
            title={t('downloads.throttle_hint')}
            className="select select-xs select-bordered w-28"
            value={bandwidthLimitBps}
            disabled={isUpdatingControls}
            onChange={(event) => void handleBandwidthChange(Number(event.target.value))}
          >
            {BANDWIDTH_PRESETS_BPS.map((preset) => (
              <option key={preset.bps} value={preset.bps}>
                {t(preset.labelKey)}
              </option>
            ))}
          </select>
        </label>
        <button
          type="button"
          className={`btn btn-xs gap-1 ${isSuspended ? 'btn-primary' : 'btn-ghost border border-base-content/15'}`}
          disabled={isUpdatingControls}
          onClick={() => void handleToggleSuspendAll()}
          aria-pressed={isSuspended}
        >
          {isSuspended ? <Play size={12} aria-hidden /> : <Pause size={12} aria-hidden />}
          <span>{t(isSuspended ? 'downloads.resume_all' : 'downloads.pause_all')}</span>
        </button>
      </div>
    </section>
  );
}
