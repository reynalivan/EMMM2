import type { DiscoverModSummaryDto } from '@/shared/api/tauri/bindings';

export type DiscoverTimeRange = 'all' | '30d' | '90d' | '180d';

export type DiscoverSecondarySort =
  'latest_updated' | 'most_liked' | 'most_downloaded' | 'most_commented';

const SECONDS_PER_DAY = 86_400;

export function parseAuthorSearchPrefix(raw: string): string | null {
  const trimmed = raw.trim();
  if (!/^user:/i.test(trimmed)) return null;
  const username = trimmed.slice(5).trim();
  return username.length > 0 ? username : null;
}

export function normalizeBlacklistList(raw: string): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const part of raw.split(',')) {
    const cleaned = part.trim().toLowerCase();
    if (!cleaned || seen.has(cleaned)) continue;
    seen.add(cleaned);
    out.push(cleaned);
  }
  return out;
}

export function matchesDiscoverBlacklist(
  item: Pick<DiscoverModSummaryDto, 'author_name' | 'name' | 'category_name' | 'subcategory_name'>,
  blockedAuthors: readonly string[],
  blockedKeywords: readonly string[],
): boolean {
  const authorLower = item.author_name.trim().toLowerCase();
  if (blockedAuthors.some((blocked) => blocked === authorLower)) {
    return true;
  }
  if (blockedKeywords.length === 0) return false;
  const haystack =
    `${item.name} ${item.category_name} ${item.subcategory_name ?? ''}`.toLowerCase();
  return blockedKeywords.some((kw) => haystack.includes(kw));
}

function getTimeRangeCutoffSeconds(range: DiscoverTimeRange, nowEpochSecs: number): number | null {
  switch (range) {
    case '30d':
      return nowEpochSecs - 30 * SECONDS_PER_DAY;
    case '90d':
      return nowEpochSecs - 90 * SECONDS_PER_DAY;
    case '180d':
      return nowEpochSecs - 180 * SECONDS_PER_DAY;
    case 'all':
      return null;
  }
}

export function filterAndSortRecentItems(
  items: readonly DiscoverModSummaryDto[],
  range: DiscoverTimeRange,
  secondarySort: DiscoverSecondarySort,
  nowEpochSecs: number = Math.floor(Date.now() / 1000),
): DiscoverModSummaryDto[] {
  const cutoff = getTimeRangeCutoffSeconds(range, nowEpochSecs);
  const filtered =
    cutoff === null
      ? [...items]
      : items.filter((item) => {
          const ts = item.date_updated || item.date_modified || item.date_added;
          return ts >= cutoff;
        });

  return filtered.sort((a, b) => {
    const aUpdated = a.date_updated ?? a.date_modified ?? a.date_added;
    const bUpdated = b.date_updated ?? b.date_modified ?? b.date_added;
    switch (secondarySort) {
      case 'most_liked':
        return b.like_count - a.like_count || bUpdated - aUpdated;
      case 'most_downloaded':
        return (b.download_count ?? 0) - (a.download_count ?? 0) || bUpdated - aUpdated;
      case 'most_commented':
        return b.post_count - a.post_count || bUpdated - aUpdated;
      case 'latest_updated':
      default:
        return bUpdated - aUpdated;
    }
  });
}
