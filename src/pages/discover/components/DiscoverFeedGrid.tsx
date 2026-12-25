import { AlertCircle, ChevronLeft, ChevronRight, Compass, RefreshCw, X } from 'lucide-react';
import { useMemo } from 'react';
import { useTranslation } from 'react-i18next';
import type {
  BrowserDownloadDto,
  DiscoverCategoryDto,
  DiscoverModSummaryDto,
} from '@/shared/api/tauri/bindings';
import type { FeedPill, NsfwMode } from '../types';
import type { TrackedDiscoverInstall } from '../model/useDiscoverInstallStore';
import type { DiscoverSecondarySort, DiscoverTimeRange } from '../utils/recentSecondarySort';
import { formatDiscoverError } from '../utils/formatDiscoverError';
import { DiscoverCard, type DiscoverModStatusKind } from './DiscoverCard';

interface DiscoverFeedGridProps {
  categories: DiscoverCategoryDto[];
  selectedCategoryId: number | undefined;
  selectedAuthor: { id: number; name: string } | null;
  activeSearch: string;
  activePill: FeedPill;
  effectiveSort: string;
  recentTimeRange: DiscoverTimeRange;
  recentSecondarySort: DiscoverSecondarySort;
  hideDownloaded?: boolean;
  blacklistRuleCount?: number;
  nsfwMode: NsfwMode;
  safeModeActive: boolean;
  isLoading: boolean;
  isFetching: boolean;
  error: unknown;
  items: DiscoverModSummaryDto[];
  displayedItems: DiscoverModSummaryDto[];
  total: number;
  page: number;
  isComplete: boolean;
  downloads: BrowserDownloadDto[];
  trackedInstalls?: Record<string, TrackedDiscoverInstall>;
  queuePositionById?: ReadonlyMap<string, number>;
  quickInstallingModId?: number | null;
  detailOpen?: boolean;
  selectedModId?: number | null;
  effectiveKnownGbIds: ReadonlySet<number>;
  enabledGbIds?: ReadonlySet<number>;
  installedGbIds?: ReadonlySet<number>;
  latestDownloadedEpochByGbId: ReadonlyMap<number, number>;
  onClearAuthor: () => void;
  onClearSearch: () => void;
  onClearHideDownloaded?: () => void;
  onClearNsfwHide?: () => void;
  onClearRecentTimeRange?: () => void;
  onClearBlacklist?: () => void;
  onRetry: () => void;
  onPageChange: (updater: (page: number) => number) => void;
  onResetFilters: () => void;
  onQuickInstall?: (item: DiscoverModSummaryDto) => void;
  onCancelDownload?: (downloadId: string) => void;
  onRetryDownload?: (downloadId: string) => void;
  onSelectMod: (mod: DiscoverModSummaryDto) => void;
  onPrefetchMod: (modId: number) => void;
}

export function DiscoverFeedGrid({
  categories,
  selectedCategoryId,
  selectedAuthor,
  activeSearch,
  activePill,
  effectiveSort,
  recentTimeRange,
  recentSecondarySort,
  hideDownloaded = false,
  blacklistRuleCount = 0,
  nsfwMode,
  safeModeActive,
  isLoading,
  isFetching,
  error,
  items,
  displayedItems,
  total,
  page,
  isComplete,
  downloads,
  trackedInstalls = {},
  queuePositionById,
  quickInstallingModId = null,
  detailOpen = false,
  selectedModId = null,
  effectiveKnownGbIds,
  enabledGbIds,
  installedGbIds,
  latestDownloadedEpochByGbId,
  onClearAuthor,
  onClearSearch,
  onClearHideDownloaded,
  onClearNsfwHide,
  onClearRecentTimeRange,
  onClearBlacklist,
  onRetry,
  onPageChange,
  onResetFilters,
  onQuickInstall,
  onCancelDownload,
  onRetryDownload,
  onSelectMod,
  onPrefetchMod,
}: DiscoverFeedGridProps) {
  const { t } = useTranslation('discover');
  const gridColsClass = detailOpen
    ? 'grid-cols-[repeat(auto-fill,minmax(275px,1fr))]'
    : 'grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 2xl:grid-cols-4';
  const showTimeRangeChip =
    recentTimeRange !== 'all' &&
    (effectiveSort === 'Generic_LatestUpdated' || effectiveSort === 'Generic_Newest');
  const showNsfwHideChip = !safeModeActive && nsfwMode === 'hide';
  const downloadIndex = useMemo(() => {
    const activeByGbId = new Map<number, { download: BrowserDownloadDto; index: number }>();
    const activeByLabel = new Map<string, { download: BrowserDownloadDto; index: number }>();
    const finishedGbIds = new Set<number>();
    const finishedLabels = new Set<string>();
    for (let index = 0; index < downloads.length; index += 1) {
      const d = downloads[index];
      const isActive =
        d.status === 'requested' ||
        d.status === 'in_progress' ||
        d.status === 'paused' ||
        d.status === 'failed';
      if (isActive) {
        if (d.gamebanana_item_id != null && !activeByGbId.has(d.gamebanana_item_id)) {
          activeByGbId.set(d.gamebanana_item_id, { download: d, index });
        }
        if (d.tab_label && !activeByLabel.has(d.tab_label)) {
          activeByLabel.set(d.tab_label, { download: d, index });
        }
      } else if (d.status === 'finished') {
        if (d.gamebanana_item_id != null) {
          finishedGbIds.add(d.gamebanana_item_id);
        }
        if (d.tab_label) {
          finishedLabels.add(d.tab_label);
        }
      }
    }
    return { activeByGbId, activeByLabel, finishedGbIds, finishedLabels };
  }, [downloads]);

  const activeFilterChipCount =
    (selectedAuthor ? 1 : 0) +
    (activeSearch ? 1 : 0) +
    (hideDownloaded && onClearHideDownloaded ? 1 : 0) +
    (showNsfwHideChip && onClearNsfwHide ? 1 : 0) +
    (showTimeRangeChip && onClearRecentTimeRange ? 1 : 0) +
    (blacklistRuleCount > 0 && onClearBlacklist ? 1 : 0);

  return (
    <>
      <div className="mb-4 flex flex-wrap items-center justify-between gap-2">
        <div className="flex flex-wrap items-center gap-2">
          <h2 className="text-sm font-semibold text-base-content">
            {selectedCategoryId !== undefined
              ? categories.find((c) => c.id === selectedCategoryId)?.name || t('categories')
              : t('community_releases')}
          </h2>
          {selectedAuthor && (
            <button
              type="button"
              onClick={onClearAuthor}
              className="badge badge-sm badge-secondary badge-outline cursor-pointer gap-1"
            >
              <span className="max-w-44 truncate">
                {t('author_filter_prefix', { author: selectedAuthor.name })}
              </span>
              <X className="h-3 w-3" aria-hidden="true" />
            </button>
          )}
          {activeSearch && (
            <button
              type="button"
              onClick={onClearSearch}
              className="badge badge-sm badge-primary badge-outline cursor-pointer gap-1"
            >
              <span className="max-w-40 truncate">{activeSearch}</span>
              <X className="h-3 w-3" aria-hidden="true" />
            </button>
          )}
          {hideDownloaded && onClearHideDownloaded && (
            <button
              type="button"
              onClick={onClearHideDownloaded}
              className="badge badge-sm badge-ghost cursor-pointer gap-1 border border-base-content/15"
            >
              <span>{t('hide_downloaded')}</span>
              <X className="h-3 w-3" aria-hidden="true" />
            </button>
          )}
          {showNsfwHideChip && onClearNsfwHide && (
            <button
              type="button"
              onClick={onClearNsfwHide}
              className="badge badge-sm badge-ghost cursor-pointer gap-1 border border-base-content/15"
            >
              <span>
                {t('nsfw_label')}: {t('nsfw.hide')}
              </span>
              <X className="h-3 w-3" aria-hidden="true" />
            </button>
          )}
          {showTimeRangeChip && onClearRecentTimeRange && (
            <button
              type="button"
              onClick={onClearRecentTimeRange}
              className="badge badge-sm badge-ghost cursor-pointer gap-1 border border-base-content/15"
            >
              <span>{t(`recent_window.${recentTimeRange}`)}</span>
              <X className="h-3 w-3" aria-hidden="true" />
            </button>
          )}
          {blacklistRuleCount > 0 && onClearBlacklist && (
            <button
              type="button"
              onClick={onClearBlacklist}
              className="badge badge-sm badge-ghost cursor-pointer gap-1 border border-base-content/15"
            >
              <span>
                {t('blacklist.active_count', {
                  count: blacklistRuleCount,
                  defaultValue: `Blocked (${blacklistRuleCount})`,
                })}
              </span>
              <X className="h-3 w-3" aria-hidden="true" />
            </button>
          )}
          {activeFilterChipCount > 1 && (
            <button
              type="button"
              onClick={onResetFilters}
              className="btn btn-ghost btn-xs text-[11px] text-base-content/70 hover:text-base-content"
            >
              {t('reset_filters')}
            </button>
          )}
        </div>

        <div className="flex items-center gap-2">
          <span className="flex items-center gap-1.5 font-mono text-xs text-base-content/65 tabular-nums">
            {(recentTimeRange !== 'all' || recentSecondarySort !== 'latest_updated') &&
              (effectiveSort === 'Generic_LatestUpdated' || effectiveSort === 'Generic_Newest') && (
                <span className="badge badge-xs badge-ghost font-sans">
                  {t('recent_window.page_scope')}
                </span>
              )}
            {isLoading
              ? '…'
              : `${displayedItems.length}${total > 0 ? ` / ${total.toLocaleString()}` : ''}`}
          </span>
        </div>
      </div>

      {isLoading ? (
        <div className={`grid gap-4 ${gridColsClass}`}>
          {Array.from({ length: 6 }).map((_, idx) => (
            <div
              key={idx}
              className="animate-pulse overflow-hidden rounded-xl border border-base-content/10 bg-base-200 motion-reduce:animate-none"
            >
              <div className="aspect-video bg-base-300" />
              <div className="space-y-2.5 p-3.5">
                <div className="h-3.5 w-3/4 rounded bg-base-300" />
                <div className="h-3 w-1/2 rounded bg-base-300" />
                <div className="h-7 w-full rounded-lg bg-base-300" />
              </div>
            </div>
          ))}
        </div>
      ) : error ? (
        <div className="mx-auto my-14 flex max-w-md flex-col items-center rounded-2xl border border-error/35 bg-base-200 p-8 text-center">
          <AlertCircle className="mb-3 h-7 w-7 text-error" />
          <p className="text-xs text-base-content/75">{formatDiscoverError(error, t)}</p>
          <button type="button" onClick={onRetry} className="btn btn-primary btn-sm mt-4 gap-2">
            <RefreshCw className="h-3.5 w-3.5" />
            <span>{t('retry')}</span>
          </button>
        </div>
      ) : displayedItems.length === 0 ? (
        <div className="mx-auto my-14 flex max-w-md flex-col items-center rounded-2xl border border-dashed border-base-300 bg-base-200/60 p-8 text-center">
          <Compass className="mb-3 h-7 w-7 text-base-content/40" />
          <h3 className="text-sm font-semibold text-base-content">
            {activePill === 'downloaded' && items.length > 0
              ? t('no_downloaded_on_page')
              : items.length > 0
                ? t('filtered_empty')
                : t('no_submissions')}
          </h3>
          <div className="mt-4 flex flex-wrap items-center justify-center gap-2">
            {items.length > 0 && !isComplete && (
              <button
                type="button"
                onClick={() => onPageChange((p) => p + 1)}
                className="btn btn-primary btn-sm"
              >
                {t('next_page_filtered')}
              </button>
            )}
            <button
              type="button"
              onClick={onResetFilters}
              className="btn btn-ghost btn-sm border border-base-content/10"
            >
              {t('reset_filters')}
            </button>
          </div>
        </div>
      ) : (
        <div
          className={`grid gap-4 transition-opacity duration-150 ${gridColsClass} ${
            isFetching && !isLoading ? 'opacity-70' : 'opacity-100'
          }`}
        >
          {displayedItems.map((item, idx) => {
            const gbMatch = downloadIndex.activeByGbId.get(item.id);
            const labelMatch = downloadIndex.activeByLabel.get(item.name);
            const activeDownload =
              gbMatch && labelMatch
                ? gbMatch.index <= labelMatch.index
                  ? gbMatch.download
                  : labelMatch.download
                : (gbMatch?.download ?? labelMatch?.download);
            const hasFinishedDownload =
              downloadIndex.finishedGbIds.has(item.id) ||
              downloadIndex.finishedLabels.has(item.name);
            const statusKind: DiscoverModStatusKind = enabledGbIds?.has(item.id)
              ? 'enabled'
              : installedGbIds?.has(item.id)
                ? 'installed'
                : hasFinishedDownload || effectiveKnownGbIds.has(item.id)
                  ? 'downloaded'
                  : 'none';
            const trackedInstall = activeDownload ? trackedInstalls[activeDownload.id] : undefined;
            const queuePosition = activeDownload
              ? (queuePositionById?.get(activeDownload.id) ?? null)
              : null;
            const dlEpoch = latestDownloadedEpochByGbId.get(item.id);
            const latestRemoteEpoch = item.date_updated || item.date_modified;
            const hasUpdate = dlEpoch !== undefined && latestRemoteEpoch > dlEpoch + 60;
            return (
              <DiscoverCard
                key={item.id}
                item={item}
                nsfwMode={nsfwMode}
                safeModeActive={safeModeActive}
                isDownloaded={effectiveKnownGbIds.has(item.id)}
                statusKind={statusKind}
                hasUpdate={hasUpdate}
                hideCategoryBadge={selectedCategoryId !== undefined}
                priority={idx < 6}
                selected={selectedModId === item.id}
                activeDownload={activeDownload}
                trackedInstall={trackedInstall}
                queuePosition={queuePosition}
                quickInstalling={quickInstallingModId === item.id}
                onQuickInstall={onQuickInstall}
                onCancelDownload={onCancelDownload}
                onRetryDownload={onRetryDownload}
                onSelect={onSelectMod}
                onPrefetch={onPrefetchMod}
              />
            );
          })}
        </div>
      )}

      {!isLoading && !error && (page > 1 || !isComplete) && (
        <div className="mt-7 flex items-center justify-between border-t border-base-content/10 pt-4">
          <span className="font-mono text-xs text-base-content/65 tabular-nums">
            {total > 0 ? total.toLocaleString() : ''}
          </span>

          <div className="flex items-center gap-1.5">
            <button
              type="button"
              disabled={page <= 1 || isFetching}
              onClick={() => onPageChange((p) => Math.max(1, p - 1))}
              className="btn btn-ghost btn-sm gap-1"
            >
              <ChevronLeft className="h-3.5 w-3.5" />
              <span>{t('prev_page')}</span>
            </button>
            <span className="min-w-8 text-center font-mono text-xs font-semibold text-base-content tabular-nums">
              {page}
            </span>
            <button
              type="button"
              disabled={isComplete || isFetching}
              onClick={() => onPageChange((p) => p + 1)}
              className="btn btn-ghost btn-sm gap-1"
            >
              <span>{t('next_page')}</span>
              <ChevronRight className="h-3.5 w-3.5" />
            </button>
          </div>
        </div>
      )}
    </>
  );
}
