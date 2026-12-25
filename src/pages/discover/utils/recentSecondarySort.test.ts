import { describe, expect, it } from 'vitest';
import type { DiscoverModSummaryDto } from '@/shared/api/tauri/bindings';
import {
  filterAndSortRecentItems,
  matchesDiscoverBlacklist,
  normalizeBlacklistList,
  parseAuthorSearchPrefix,
} from './recentSecondarySort';

function makeMod(overrides: Partial<DiscoverModSummaryDto>): DiscoverModSummaryDto {
  return {
    id: 1,
    name: 'Test Mod',
    profile_url: 'https://gamebanana.com/mods/1',
    thumbnail_url: null,
    images: [],
    author_name: 'Alice',
    author_avatar: null,
    author_id: 10,
    author_url: null,
    category_name: 'Skins',
    subcategory_name: 'Raiden',
    mapped_category: 'Character',
    like_count: 10,
    view_count: 100,
    post_count: 2,
    download_count: 50,
    date_added: 1_000_000,
    date_modified: 1_000_000,
    date_updated: 1_000_000,
    is_nsfw: false,
    is_obsolete: false,
    was_featured: false,
    has_files: true,
    version: '1.0',
    ...overrides,
  };
}

describe('recentSecondarySort', () => {
  it('parses user: prefix cleanly', () => {
    expect(parseAuthorSearchPrefix('user:Alice')).toBe('Alice');
    expect(parseAuthorSearchPrefix('USER:  Bob ')).toBe('Bob');
    expect(parseAuthorSearchPrefix('user:   ')).toBeNull();
    expect(parseAuthorSearchPrefix('raiden')).toBeNull();
  });

  it('normalizes and matches author and keyword blacklists', () => {
    const authors = normalizeBlacklistList(' SpamAuthor , spamauthor, BadDev ');
    const keywords = normalizeBlacklistList('recolor, WIP');
    expect(authors).toEqual(['spamauthor', 'baddev']);
    expect(keywords).toEqual(['recolor', 'wip']);

    expect(
      matchesDiscoverBlacklist(
        makeMod({ author_name: 'SpamAuthor', name: 'Cool Outfit' }),
        authors,
        keywords,
      ),
    ).toBe(true);
    expect(
      matchesDiscoverBlacklist(
        makeMod({ author_name: 'GoodDev', name: 'Blue Recolor' }),
        authors,
        keywords,
      ),
    ).toBe(true);
    expect(
      matchesDiscoverBlacklist(
        makeMod({ author_name: 'GoodDev', name: 'Full Skin' }),
        authors,
        keywords,
      ),
    ).toBe(false);
  });

  it('filters by time window and sorts by secondary metric', () => {
    const now = 10_000_000;
    const day = 86_400;
    const mods = [
      makeMod({ id: 1, date_updated: now - 10 * day, like_count: 50, download_count: 20 }),
      makeMod({ id: 2, date_updated: now - 5 * day, like_count: 200, download_count: 5 }),
      makeMod({ id: 3, date_updated: now - 60 * day, like_count: 999, download_count: 999 }),
    ];

    const result = filterAndSortRecentItems(mods, '30d', 'most_liked', now);
    expect(result.map((m) => m.id)).toEqual([2, 1]);

    const allByDl = filterAndSortRecentItems(mods, 'all', 'most_downloaded', now);
    expect(allByDl.map((m) => m.id)).toEqual([3, 1, 2]);
  });
});
