export type FeedPill = 'all' | 'featured' | 'downloaded' | 'updates';

export type NsfwMode = 'blur' | 'hide' | 'show';

export const SORT_OPTIONS: Array<{ value: string; labelKey: string }> = [
  { value: 'Generic_Default', labelKey: 'sort.default' },
  { value: 'Generic_LatestUpdated', labelKey: 'sort.latest_updated' },
  { value: 'Generic_Newest', labelKey: 'sort.newest' },
  { value: 'Generic_MostLiked', labelKey: 'sort.most_liked' },
  { value: 'Generic_MostDownloaded', labelKey: 'sort.most_downloaded' },
  { value: 'Generic_MostViewed', labelKey: 'sort.most_viewed' },
];
