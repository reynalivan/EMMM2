import type {
  BrowserDownloadDto,
  DiscoverCategoryDto,
  DiscoverModSummaryDto,
  ModUpdateCheckDto,
} from '@/shared/api/tauri/bindings';
import type { FeedPill, NsfwMode } from '../types';
import {
  filterAndSortRecentItems,
  matchesDiscoverBlacklist,
  type DiscoverSecondarySort,
  type DiscoverTimeRange,
} from './recentSecondarySort';
import { parseDownloadEpochSecs } from '../hooks/useDiscoverPreferences';

export function computeQueuePositionById(downloads: BrowserDownloadDto[]): Map<string, number> {
  const queued = downloads
    .filter((d) => d.status === 'requested')
    .sort((a, b) => a.queue_order - b.queue_order);
  const map = new Map<string, number>();
  queued.forEach((d, idx) => map.set(d.id, idx + 1));
  return map;
}

export function computeInstalledGbSets(modUpdates: ModUpdateCheckDto[]): {
  enabledGbIds: Set<number>;
  installedGbIds: Set<number>;
} {
  const enabled = new Set<number>();
  const installed = new Set<number>();
  for (const entry of modUpdates) {
    if (!entry.gb_item_id || entry.gb_item_id <= 0) continue;
    installed.add(entry.gb_item_id);
    const leaf = (entry.folder_path ?? '').split(/[\\/]/).filter(Boolean).pop() ?? '';
    if (leaf && !/^disabled\s/i.test(leaf)) {
      enabled.add(entry.gb_item_id);
    }
  }
  return { enabledGbIds: enabled, installedGbIds: installed };
}

export function computeEffectiveKnownGbIds(
  knownGbIds: Set<number>,
  downloads: BrowserDownloadDto[],
): Set<number> {
  const ids = new Set<number>(knownGbIds);
  for (const d of downloads) {
    if (d.gamebanana_item_id != null && (d.status === 'finished' || d.status === 'imported')) {
      ids.add(d.gamebanana_item_id);
    }
  }
  return ids;
}

export function computeLatestDownloadedEpochs(
  downloads: BrowserDownloadDto[],
): Map<number, number> {
  const map = new Map<number, number>();
  for (const d of downloads) {
    if (d.gamebanana_item_id == null || (d.status !== 'finished' && d.status !== 'imported')) {
      continue;
    }
    const epoch = parseDownloadEpochSecs(d.finished_at ?? d.started_at);
    if (epoch === null) continue;
    const prev = map.get(d.gamebanana_item_id);
    if (prev === undefined || epoch > prev) {
      map.set(d.gamebanana_item_id, epoch);
    }
  }
  return map;
}

export function filterDiscoverFeedItems(params: {
  items: DiscoverModSummaryDto[];
  safeModeActive: boolean;
  safetyKeywords: string[];
  nsfwMode: NsfwMode;
  blockedAuthors: string[];
  blockedKeywords: string[];
  selectedCategory: DiscoverCategoryDto | undefined;
  activeSearch: string;
  hideDownloaded: boolean;
  effectiveKnownGbIds: Set<number>;
  activePill: FeedPill;
  effectiveSort: string;
  recentTimeRange: DiscoverTimeRange;
  recentSecondarySort: DiscoverSecondarySort;
}): DiscoverModSummaryDto[] {
  const {
    items,
    safeModeActive,
    safetyKeywords,
    nsfwMode,
    blockedAuthors,
    blockedKeywords,
    selectedCategory,
    activeSearch,
    hideDownloaded,
    effectiveKnownGbIds,
    activePill,
    effectiveSort,
    recentTimeRange,
    recentSecondarySort,
  } = params;

  const filtered = items.filter((item) => {
    if (safeModeActive) {
      if (item.is_nsfw) return false;
      const lowerName = item.name.toLowerCase();
      const lowerCat = item.category_name.toLowerCase();
      if (safetyKeywords.some((kw) => lowerName.includes(kw) || lowerCat.includes(kw))) {
        return false;
      }
    } else if (nsfwMode === 'hide' && item.is_nsfw) {
      return false;
    }

    if (matchesDiscoverBlacklist(item, blockedAuthors, blockedKeywords)) {
      return false;
    }

    if (selectedCategory && activeSearch) {
      const sameCategoryName =
        item.category_name.toLowerCase() === selectedCategory.name.toLowerCase();
      const sameMappedCategory = item.mapped_category === selectedCategory.mapped_category;
      if (!sameCategoryName && !sameMappedCategory) return false;
    }

    const isDl = effectiveKnownGbIds.has(item.id);
    if (hideDownloaded && isDl) return false;
    if (activePill === 'downloaded' && !isDl) return false;
    return true;
  });

  const recentEligible =
    effectiveSort === 'Generic_LatestUpdated' || effectiveSort === 'Generic_Newest';
  if (recentEligible && (recentTimeRange !== 'all' || recentSecondarySort !== 'latest_updated')) {
    return filterAndSortRecentItems(filtered, recentTimeRange, recentSecondarySort);
  }
  return filtered;
}
