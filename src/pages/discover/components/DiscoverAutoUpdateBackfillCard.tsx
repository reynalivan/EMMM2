import { useEffect, useRef, useState } from 'react';
import { listen } from '@tauri-apps/api/event';
import { useQueryClient } from '@tanstack/react-query';
import { CalendarClock, ChevronDown, ImagePlus, Loader2, Square } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useSettings } from '@/entities/settings';
import { commands, type DiscoverBackfillSummaryDto } from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { publishQueryInvalidations, publishQueryScopes } from '@/shared/lib/queryRefresh';
import { toast } from '@/shared/ui/toast';

interface BackfillProgressPayload {
  gameId: string;
  processed: number;
  total: number;
  previewsAdded: number;
  metadataUpdated: number;
  skipped: number;
  failed: number;
  done: boolean;
  cancelled: boolean;
}

interface DiscoverAutoUpdateBackfillCardProps {
  gameId: string;
  isOffline: boolean;
}

const DEFAULT_AUTO_UPDATE = {
  enabled: false,
  interval_days: 7,
  last_run_utc_date: null as string | null,
  check_all_games: true,
};

export function DiscoverAutoUpdateBackfillCard({
  gameId,
  isOffline,
}: DiscoverAutoUpdateBackfillCardProps) {
  const { t } = useTranslation('discover');
  const queryClient = useQueryClient();
  const { settings, saveSettingsAsync } = useSettings();
  const autoUpdate = settings?.discover_auto_update ?? DEFAULT_AUTO_UPDATE;
  const intervalDays = autoUpdate.interval_days ?? DEFAULT_AUTO_UPDATE.interval_days;

  const [expandedPanel, setExpandedPanel] = useState<'none' | 'schedule' | 'backfill'>('none');
  const [intervalDraft, setIntervalDraft] = useState(String(intervalDays));
  const [overwriteExisting, setOverwriteExisting] = useState(false);
  const [isBackfilling, setIsBackfilling] = useState(false);
  const [progress, setProgress] = useState<BackfillProgressPayload | null>(null);
  const [summary, setSummary] = useState<DiscoverBackfillSummaryDto | null>(null);
  const activeGameIdRef = useRef(gameId);

  useEffect(() => {
    activeGameIdRef.current = gameId;
  }, [gameId]);

  useEffect(() => {
    setIntervalDraft(String(intervalDays));
  }, [intervalDays]);

  useEffect(() => {
    setIsBackfilling(false);
    setProgress(null);
    setSummary(null);
  }, [gameId]);

  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | null = null;
    void listen<BackfillProgressPayload>('discover:backfill-progress', (event) => {
      if (!active || event.payload.gameId !== gameId) return;
      setProgress(event.payload);
    })
      .then((fn) => {
        if (active) unlisten = fn;
        else fn();
      })
      .catch((err: unknown) => {
        console.error('Failed to register discover backfill progress listener', err);
      });
    return () => {
      active = false;
      unlisten?.();
    };
  }, [gameId]);

  const updateSchedule = async (patch: Partial<typeof DEFAULT_AUTO_UPDATE>) => {
    if (!settings) return;
    try {
      const nextInterval = Math.min(365, Math.max(1, patch.interval_days ?? intervalDays));
      await saveSettingsAsync({
        ...settings,
        discover_auto_update: {
          ...autoUpdate,
          ...patch,
          interval_days: nextInterval,
        },
      });
    } catch (err) {
      toast.error(formatAppError(err));
    }
  };

  const commitIntervalDraft = () => {
    const parsed = Number.parseInt(intervalDraft, 10);
    if (!Number.isFinite(parsed)) {
      setIntervalDraft(String(intervalDays));
      return;
    }
    const clamped = Math.min(365, Math.max(1, parsed));
    setIntervalDraft(String(clamped));
    if (clamped !== intervalDays) {
      void updateSchedule({ interval_days: clamped });
    }
  };

  const handleBackfill = async () => {
    if (isOffline || isBackfilling) return;
    const requestGameId = gameId;
    setIsBackfilling(true);
    setSummary(null);
    try {
      const res = await commands.discoverBackfillLinkedMods({
        game_id: requestGameId,
        fetch_metadata: true,
        fetch_previews: true,
        overwrite_existing: overwriteExisting,
        max_previews_per_mod: 3,
      });
      if (activeGameIdRef.current !== requestGameId) return;
      setSummary(res);
      if (res.previews_added > 0 || res.metadata_updated > 0) {
        void publishQueryInvalidations(queryClient, [['previewImages']], 'active');
        void publishQueryScopes(
          queryClient,
          ['previewDetails', 'workspaceViewModel', 'folderStructure', 'objectCounts'],
          'active',
        );
      }
      toast.success(
        t(res.cancelled ? 'backfill.cancelled' : 'backfill.completed', {
          previews: res.previews_added,
          metadata: res.metadata_updated,
        }),
      );
    } catch (err) {
      if (activeGameIdRef.current !== requestGameId) return;
      toast.error(formatAppError(err));
    } finally {
      if (activeGameIdRef.current === requestGameId) {
        setIsBackfilling(false);
      }
    }
  };

  const handleCancel = () => {
    void commands.discoverCancelBackfill().catch((err) => toast.error(formatAppError(err)));
  };

  const percent =
    progress && progress.total > 0 ? Math.round((progress.processed / progress.total) * 100) : 0;

  const showBackfillPanel = expandedPanel === 'backfill' || isBackfilling;

  return (
    <div className="space-y-2">
      <div className="flex flex-wrap items-center gap-2">
        <button
          type="button"
          className={`btn btn-xs gap-1.5 ${
            expandedPanel === 'schedule' ? 'btn-neutral' : 'btn-ghost border border-base-content/10'
          }`}
          onClick={() => setExpandedPanel((cur) => (cur === 'schedule' ? 'none' : 'schedule'))}
        >
          <CalendarClock className="size-3.5" aria-hidden="true" />
          <span>{t('auto_update.title')}</span>
          {autoUpdate.enabled && (
            <span className="badge badge-primary badge-xs tabular-nums">{intervalDays}d</span>
          )}
          <ChevronDown
            className={`size-3 transition-transform ${
              expandedPanel === 'schedule' ? 'rotate-180' : ''
            }`}
            aria-hidden="true"
          />
        </button>

        <button
          type="button"
          className={`btn btn-xs gap-1.5 ${
            showBackfillPanel ? 'btn-neutral' : 'btn-ghost border border-base-content/10'
          }`}
          onClick={() => setExpandedPanel((cur) => (cur === 'backfill' ? 'none' : 'backfill'))}
        >
          {isBackfilling ? (
            <Loader2 className="size-3.5 animate-spin" aria-hidden="true" />
          ) : (
            <ImagePlus className="size-3.5" aria-hidden="true" />
          )}
          <span>{t('backfill.title')}</span>
          <ChevronDown
            className={`size-3 transition-transform ${showBackfillPanel ? 'rotate-180' : ''}`}
            aria-hidden="true"
          />
        </button>
      </div>

      {expandedPanel === 'schedule' && (
        <div className="rounded-xl border border-base-content/10 bg-base-200 px-4 py-3 space-y-2.5">
          <div className="flex items-center justify-between gap-2">
            <p className="text-[11px] text-base-content/70">{t('auto_update.desc')}</p>
            <input
              type="checkbox"
              className="toggle toggle-sm toggle-primary shrink-0"
              checked={autoUpdate.enabled}
              disabled={!settings}
              aria-label={t('auto_update.title')}
              onChange={(e) => void updateSchedule({ enabled: e.target.checked })}
            />
          </div>
          <div className="flex flex-wrap items-center gap-3 text-xs">
            <label className="flex items-center gap-1.5">
              <span className="text-base-content/70">{t('auto_update.interval_label')}</span>
              <input
                type="number"
                min={1}
                max={365}
                className="input input-bordered input-xs w-16 tabular-nums"
                value={intervalDraft}
                disabled={!settings}
                onChange={(e) => setIntervalDraft(e.target.value)}
                onBlur={commitIntervalDraft}
                onKeyDown={(e) => {
                  if (e.key === 'Enter') commitIntervalDraft();
                }}
              />
            </label>
            <label className="flex cursor-pointer items-center gap-1.5">
              <input
                type="checkbox"
                className="checkbox checkbox-xs checkbox-primary"
                checked={autoUpdate.check_all_games}
                disabled={!settings}
                onChange={(e) => void updateSchedule({ check_all_games: e.target.checked })}
              />
              <span className="text-base-content/70">{t('auto_update.all_games')}</span>
            </label>
            {autoUpdate.last_run_utc_date && (
              <span className="text-[11px] text-base-content/70">
                {t('auto_update.last_run', { date: autoUpdate.last_run_utc_date })}
              </span>
            )}
          </div>
        </div>
      )}

      {showBackfillPanel && (
        <div className="rounded-xl border border-base-content/10 bg-base-200 px-4 py-3 space-y-2.5">
          <p className="text-[11px] text-base-content/70">{t('backfill.desc')}</p>
          <div className="flex flex-wrap items-center gap-2">
            <label className="flex cursor-pointer items-center gap-1.5 text-xs">
              <input
                type="checkbox"
                className="checkbox checkbox-xs checkbox-warning"
                checked={overwriteExisting}
                disabled={isBackfilling}
                onChange={(e) => setOverwriteExisting(e.target.checked)}
              />
              <span className="text-base-content/75">{t('backfill.overwrite')}</span>
            </label>
            <button
              type="button"
              className="btn btn-outline btn-xs"
              disabled={isOffline || isBackfilling}
              onClick={() => void handleBackfill()}
            >
              {isBackfilling ? (
                <Loader2 className="size-3.5 animate-spin" aria-hidden="true" />
              ) : (
                <ImagePlus className="size-3.5" aria-hidden="true" />
              )}
              <span>{t('backfill.run_btn')}</span>
            </button>
            {isBackfilling && (
              <button
                type="button"
                className="btn btn-ghost btn-xs text-error"
                onClick={handleCancel}
              >
                <Square className="size-3.5" aria-hidden="true" />
                <span>{t('backfill.cancel_btn')}</span>
              </button>
            )}
          </div>
          {isBackfilling && progress && (
            <div className="space-y-1">
              <progress className="progress progress-primary w-full" value={percent} max={100} />
              <div className="text-[11px] text-base-content/65">
                {t('backfill.progress', {
                  processed: progress.processed,
                  total: progress.total,
                  previews: progress.previewsAdded,
                })}
              </div>
            </div>
          )}
          {summary && (
            <div className="text-[11px] text-base-content/75">
              {t('backfill.summary', {
                previews: summary.previews_added,
                metadata: summary.metadata_updated,
                skipped: summary.skipped,
                failed: summary.failed,
              })}
            </div>
          )}
        </div>
      )}
    </div>
  );
}
