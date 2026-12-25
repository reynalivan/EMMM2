import { useEffect, useRef, useState } from 'react';
import {
  AlertCircle,
  Check,
  CheckCircle2,
  Download,
  Eye,
  EyeOff,
  Heart,
  ImageOff,
  Loader2,
  PackageCheck,
  RefreshCw,
  RotateCcw,
  User,
  X,
} from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { BrowserDownloadDto, DiscoverModSummaryDto } from '@/shared/api/tauri/bindings';
import type { TrackedDiscoverInstall } from '../model/useDiscoverInstallStore';
import { useNsfwOverridesStore } from '../stores/useNsfwOverridesStore';
import type { NsfwMode } from '../types';

export type DiscoverModStatusKind = 'none' | 'downloaded' | 'installed' | 'enabled';

interface DiscoverCardProps {
  item: DiscoverModSummaryDto;
  nsfwMode: NsfwMode;
  safeModeActive: boolean;
  isDownloaded: boolean;
  statusKind?: DiscoverModStatusKind;
  hasUpdate?: boolean;
  hideCategoryBadge?: boolean;
  priority?: boolean;
  selected?: boolean;
  activeDownload?: BrowserDownloadDto;
  trackedInstall?: TrackedDiscoverInstall;
  queuePosition?: number | null;
  quickInstalling?: boolean;
  onQuickInstall?: (item: DiscoverModSummaryDto) => void;
  onCancelDownload?: (downloadId: string) => void;
  onRetryDownload?: (downloadId: string) => void;
  onSelect: (item: DiscoverModSummaryDto) => void;
  onPrefetch?: (modId: number) => void;
}

function formatCompactNumber(num: number): string {
  if (!Number.isFinite(num)) return '0';
  if (num >= 1_000_000) return `${(num / 1_000_000).toFixed(1)}M`;
  if (num >= 1_000) return `${(num / 1_000).toFixed(1)}k`;
  return String(num);
}

function formatRelativeDate(timestampSec: number): string {
  if (!timestampSec) return '';
  const ms = timestampSec > 1e12 ? timestampSec : timestampSec * 1000;
  const diffSec = Math.max(0, Math.floor((Date.now() - ms) / 1000));
  if (diffSec < 3600) return `${Math.max(1, Math.floor(diffSec / 60))}m`;
  if (diffSec < 86400) return `${Math.floor(diffSec / 3600)}h`;
  if (diffSec < 2_592_000) return `${Math.floor(diffSec / 86400)}d`;
  return new Date(ms).toLocaleDateString(undefined, {
    month: 'short',
    day: 'numeric',
    year: 'numeric',
  });
}

export function DiscoverCard({
  item,
  nsfwMode,
  safeModeActive,
  isDownloaded,
  statusKind,
  hasUpdate = false,
  hideCategoryBadge = false,
  priority = false,
  selected = false,
  activeDownload,
  trackedInstall,
  queuePosition = null,
  quickInstalling = false,
  onQuickInstall,
  onCancelDownload,
  onRetryDownload,
  onSelect,
  onPrefetch,
}: DiscoverCardProps) {
  const { t } = useTranslation('discover');
  const override = useNsfwOverridesStore((state) => state.overrides[item.id]);
  const setOverride = useNsfwOverridesStore((state) => state.setOverride);
  const clearOverride = useNsfwOverridesStore((state) => state.clearOverride);
  const [imgLoaded, setImgLoaded] = useState(false);
  const [imgError, setImgError] = useState(false);
  const [avatarError, setAvatarError] = useState(false);
  const prefetchTimerRef = useRef<number | null>(null);

  const previewSrc = item.thumbnail_url || item.images?.[0];

  useEffect(() => {
    setImgLoaded(false);
    setImgError(false);
  }, [previewSrc]);

  useEffect(() => {
    setAvatarError(false);
  }, [item.author_avatar]);

  useEffect(() => {
    return () => {
      if (prefetchTimerRef.current !== null) {
        window.clearTimeout(prefetchTimerRef.current);
      }
    };
  }, []);

  const clearPrefetchTimer = () => {
    if (prefetchTimerRef.current !== null) {
      window.clearTimeout(prefetchTimerRef.current);
      prefetchTimerRef.current = null;
    }
  };

  const scheduleHoverPrefetch = () => {
    if (!onPrefetch || (typeof navigator !== 'undefined' && !navigator.onLine)) return;
    clearPrefetchTimer();
    prefetchTimerRef.current = window.setTimeout(() => {
      prefetchTimerRef.current = null;
      onPrefetch(item.id);
    }, 380);
  };

  const triggerImmediatePrefetch = () => {
    clearPrefetchTimer();
    if (typeof navigator !== 'undefined' && !navigator.onLine) return;
    onPrefetch?.(item.id);
  };

  const isBlurred =
    !safeModeActive &&
    item.is_nsfw &&
    (override === 'blur' || (override !== 'show' && nsfwMode === 'blur'));
  const showResetOverride = !safeModeActive && item.is_nsfw && override !== undefined && !isBlurred;
  const isInstallingPhase = trackedInstall?.phase === 'installing';
  const isQueued = activeDownload?.status === 'requested';
  const isDownloading = activeDownload?.status === 'in_progress';
  const isPaused = activeDownload?.status === 'paused';
  const isFailed = activeDownload?.status === 'failed' || trackedInstall?.phase === 'failed';
  const effectiveStatus: DiscoverModStatusKind =
    statusKind ?? (isDownloaded ? 'downloaded' : 'none');
  const bottomSlotOverridden =
    isInstallingPhase ||
    isDownloading ||
    isQueued ||
    isPaused ||
    (isFailed && Boolean(activeDownload)) ||
    hasUpdate;
  const progressPct =
    activeDownload?.bytes_total && activeDownload.bytes_total > 0
      ? Math.min(
          100,
          Math.round((activeDownload.bytes_received / activeDownload.bytes_total) * 100),
        )
      : 0;

  return (
    <article
      role="button"
      tabIndex={0}
      aria-label={item.name}
      onClick={() => onSelect(item)}
      onMouseEnter={scheduleHoverPrefetch}
      onMouseLeave={clearPrefetchTimer}
      onPointerDown={triggerImmediatePrefetch}
      onFocus={scheduleHoverPrefetch}
      onBlur={clearPrefetchTimer}
      onKeyDown={(e) => {
        if (e.key === 'Enter' || e.key === ' ') {
          e.preventDefault();
          onSelect(item);
        }
      }}
      aria-pressed={selected}
      className={`group relative flex cursor-pointer flex-col overflow-hidden rounded-xl border bg-base-200 transition-[border-color,transform] duration-150 ease-[cubic-bezier(0.23,1,0.32,1)] hover:-translate-y-px hover:border-primary/50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary active:scale-[0.98] motion-reduce:transform-none motion-reduce:transition-none ${
        selected ? 'border-primary ring-1 ring-primary/40' : 'border-base-content/10'
      }`}
    >
      <div className="relative aspect-video w-full overflow-hidden bg-base-300">
        {previewSrc && !imgError ? (
          <>
            {!imgLoaded && (
              <div aria-hidden="true" className="absolute inset-0 animate-pulse bg-base-300/80" />
            )}
            <img
              src={previewSrc}
              alt={item.name}
              loading="lazy"
              decoding="async"
              fetchPriority={priority ? 'high' : 'low'}
              onLoad={() => setImgLoaded(true)}
              onError={() => setImgError(true)}
              className={`h-full w-full object-cover transition-opacity duration-150 motion-reduce:transition-none ${
                imgLoaded ? 'opacity-100' : 'opacity-0'
              } ${isBlurred ? 'scale-110 blur-xl brightness-50' : ''}`}
            />
          </>
        ) : (
          <div className="flex h-full w-full items-center justify-center bg-base-300/60 text-base-content/50">
            <ImageOff className="h-6 w-6" />
          </div>
        )}

        <div className="pointer-events-none absolute left-2.5 top-2.5 z-10 flex items-center gap-1.5">
          {!hideCategoryBadge && (
            <span className="badge badge-sm border-0 bg-base-100/90 text-base-content">
              {item.category_name || t('default_category')}
            </span>
          )}
          {item.is_obsolete ? (
            <span className="badge badge-sm badge-error">{t('obsolete_badge')}</span>
          ) : item.was_featured ? (
            <span className="badge badge-sm badge-primary">{t('featured_badge')}</span>
          ) : null}
        </div>

        {isBlurred && (
          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation();
              setOverride(item.id, 'show');
            }}
            className="absolute inset-0 z-20 flex flex-col items-center justify-center gap-1.5 bg-base-100/70 backdrop-blur-md transition hover:bg-base-100/55"
          >
            <span className="flex h-8 w-8 items-center justify-center rounded-full border border-primary/40 bg-base-200 text-primary">
              <EyeOff className="h-3.5 w-3.5" />
            </span>
            <span className="text-[11px] font-medium text-base-content">{t('click_to_view')}</span>
          </button>
        )}
        {showResetOverride && (
          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation();
              clearOverride(item.id);
            }}
            title={t('nsfw.reset_override')}
            aria-label={t('nsfw.reset_override')}
            className="btn btn-circle btn-xs absolute bottom-2 right-2 z-20 border-0 bg-base-100/90 text-base-content hover:bg-base-100"
          >
            <RotateCcw className="h-3 w-3" />
          </button>
        )}
      </div>

      <div className="flex flex-1 flex-col justify-between p-3">
        <div>
          <h3 className="truncate text-[13px] font-semibold text-base-content transition-colors group-hover:text-primary">
            {item.name}
          </h3>
          <div className="mt-1 flex items-center justify-between gap-2 text-[11px] text-base-content/70">
            <div className="flex min-w-0 items-center gap-1.5">
              {item.author_avatar && !avatarError ? (
                <img
                  src={item.author_avatar}
                  alt={item.author_name}
                  loading="lazy"
                  onError={() => setAvatarError(true)}
                  className="h-4 w-4 shrink-0 rounded-full object-cover"
                />
              ) : (
                <User className="h-3 w-3 shrink-0 text-base-content/65" />
              )}
              <span className="truncate">{item.author_name || t('unknown_author')}</span>
            </div>
            <span className="flex shrink-0 items-center gap-1.5 text-[11px] text-base-content/70 tabular-nums">
              {item.version && <span>v{item.version.replace(/^v/i, '')}</span>}
              <span>{formatRelativeDate(item.date_modified || item.date_added)}</span>
            </span>
          </div>
          <div className="mt-1.5 flex items-center justify-between gap-2 text-[11px] text-base-content/70 tabular-nums">
            <div className="flex items-center gap-2.5">
              <span className="inline-flex items-center gap-1">
                <Heart className="h-3 w-3 text-primary/80" aria-hidden="true" />
                {formatCompactNumber(item.like_count)}
              </span>
              {item.download_count != null && (
                <span className="inline-flex items-center gap-1">
                  <Download className="h-3 w-3" aria-hidden="true" />
                  {formatCompactNumber(item.download_count)}
                </span>
              )}
              <span className="inline-flex items-center gap-1">
                <Eye className="h-3 w-3" aria-hidden="true" />
                {formatCompactNumber(item.view_count)}
              </span>
            </div>
            {bottomSlotOverridden && effectiveStatus !== 'none' && (
              <span
                className={`inline-flex shrink-0 items-center gap-1 font-medium ${
                  effectiveStatus === 'installed' ? 'text-info' : 'text-success'
                }`}
              >
                {effectiveStatus === 'enabled' ? (
                  <>
                    <CheckCircle2 className="h-3 w-3" aria-hidden="true" />
                    <span>{t('enabled_badge', 'Enabled')}</span>
                  </>
                ) : effectiveStatus === 'installed' ? (
                  <>
                    <PackageCheck className="h-3 w-3" aria-hidden="true" />
                    <span>{t('installed_badge', 'Installed')}</span>
                  </>
                ) : (
                  <>
                    <Check className="h-3 w-3" aria-hidden="true" />
                    <span>{t('downloaded_badge')}</span>
                  </>
                )}
              </span>
            )}
          </div>
        </div>

        <div className="mt-2 flex min-h-7 items-center">
          {isInstallingPhase ? (
            <div className="w-full space-y-1">
              <div className="flex items-center justify-between text-[11px]">
                <span className="inline-flex items-center gap-1 font-medium text-primary">
                  <Loader2 className="h-3 w-3 animate-spin" aria-hidden="true" />
                  <span>{t('queue.installing', 'Installing...')}</span>
                </span>
              </div>
              <progress className="progress progress-primary h-1.5 w-full" max={100} />
            </div>
          ) : isDownloading ? (
            <div className="w-full space-y-1">
              <div className="flex items-center justify-between text-[11px]">
                <span className="font-medium text-primary">{t('detail.downloading_btn')}</span>
                <span className="font-mono text-base-content tabular-nums">{progressPct}%</span>
              </div>
              <progress
                className="progress progress-primary h-1.5 w-full"
                value={progressPct}
                max={100}
              />
            </div>
          ) : isQueued ? (
            <div className="w-full space-y-1">
              <div className="flex items-center justify-between gap-1 text-[11px]">
                <span className="font-medium text-base-content/75 tabular-nums">
                  {queuePosition
                    ? t('queue.queued_position', {
                        position: queuePosition,
                        defaultValue: `Queued #${queuePosition}`,
                      })
                    : t('detail.queued_btn')}
                </span>
                {activeDownload && onCancelDownload && (
                  <button
                    type="button"
                    aria-label={t('detail.cancel')}
                    title={t('detail.cancel')}
                    onClick={(e) => {
                      e.stopPropagation();
                      onCancelDownload(activeDownload.id);
                    }}
                    className="btn btn-ghost btn-xs btn-square h-4 min-h-4 w-4 text-error opacity-80 hover:opacity-100"
                  >
                    <X className="h-3 w-3" aria-hidden="true" />
                  </button>
                )}
              </div>
              <progress className="progress h-1.5 w-full opacity-55" value={0} max={100} />
            </div>
          ) : isPaused ? (
            <div className="w-full space-y-1">
              <div className="flex items-center justify-between text-[11px]">
                <span className="font-medium text-warning">{t('detail.paused_btn')}</span>
                <span className="font-mono text-base-content/75 tabular-nums">{progressPct}%</span>
              </div>
              <progress
                className="progress progress-warning h-1.5 w-full"
                value={progressPct}
                max={100}
              />
            </div>
          ) : isFailed && activeDownload ? (
            <button
              type="button"
              onClick={(e) => {
                e.stopPropagation();
                if (onRetryDownload) {
                  onRetryDownload(activeDownload.id);
                } else {
                  onSelect(item);
                }
              }}
              className="btn btn-error btn-outline btn-xs h-7 min-h-7 w-full gap-1.5"
            >
              <AlertCircle className="h-3 w-3" aria-hidden="true" />
              <span>{t('queue.retry', 'Retry')}</span>
            </button>
          ) : hasUpdate ? (
            <button
              type="button"
              onClick={(e) => {
                e.stopPropagation();
                onSelect(item);
              }}
              className="btn btn-warning btn-xs h-7 min-h-7 w-full gap-1.5"
            >
              <RefreshCw className="h-3 w-3" aria-hidden="true" />
              <span>{t('update_badge')}</span>
            </button>
          ) : effectiveStatus === 'enabled' ? (
            <button
              type="button"
              onClick={(e) => {
                e.stopPropagation();
                onSelect(item);
              }}
              className="btn btn-ghost btn-xs h-7 min-h-7 w-full gap-1.5 border border-success/30 text-success hover:bg-success/10"
            >
              <CheckCircle2 className="h-3 w-3" aria-hidden="true" />
              <span>{t('enabled_badge', 'Enabled')}</span>
            </button>
          ) : effectiveStatus === 'installed' ? (
            <button
              type="button"
              onClick={(e) => {
                e.stopPropagation();
                onSelect(item);
              }}
              className="btn btn-ghost btn-xs h-7 min-h-7 w-full gap-1.5 border border-info/30 text-info hover:bg-info/10"
            >
              <PackageCheck className="h-3 w-3" aria-hidden="true" />
              <span>{t('installed_badge', 'Installed')}</span>
            </button>
          ) : effectiveStatus === 'downloaded' ? (
            <button
              type="button"
              onClick={(e) => {
                e.stopPropagation();
                onSelect(item);
              }}
              className="btn btn-ghost btn-xs h-7 min-h-7 w-full gap-1.5 border border-success/25 text-success hover:bg-success/10"
            >
              <Check className="h-3 w-3" aria-hidden="true" />
              <span>{t('downloaded_badge')}</span>
            </button>
          ) : item.has_files && !item.is_obsolete ? (
            <button
              type="button"
              disabled={quickInstalling}
              onClick={(e) => {
                e.stopPropagation();
                if (onQuickInstall) {
                  onQuickInstall(item);
                } else {
                  onSelect(item);
                }
              }}
              className="btn btn-primary btn-xs h-7 min-h-7 w-full gap-1.5"
            >
              {quickInstalling ? (
                <Loader2 className="h-3 w-3 animate-spin" aria-hidden="true" />
              ) : (
                <Download className="h-3 w-3" aria-hidden="true" />
              )}
              <span>{t('detail.install_btn', 'Install')}</span>
            </button>
          ) : null}
        </div>
      </div>
    </article>
  );
}
