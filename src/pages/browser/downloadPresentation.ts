import { convertFileSrc } from '@tauri-apps/api/core';
import type { BrowserDownloadItem } from './types';

export const DOWNLOADS_VIRTUAL_THRESHOLD = 40;

export type DownloadListFilter = 'all' | 'active' | 'ready' | 'history';

export function isDownloadFileMissing(item: BrowserDownloadItem): boolean {
  return item.status === 'finished' && Boolean(item.file_missing);
}

export function getActiveDownloadIdsForTab(
  downloads: ReadonlyArray<BrowserDownloadItem> | undefined,
  tabLabel: string,
): string[] {
  if (!downloads?.length) return [];
  return downloads
    .filter(
      (item) =>
        item.tab_label === tabLabel &&
        (item.status === 'requested' || item.status === 'in_progress' || item.status === 'paused'),
    )
    .map((item) => item.id);
}

export function hasActiveDownloadForTab(
  downloads: ReadonlyArray<BrowserDownloadItem> | undefined,
  tabLabel: string,
): boolean {
  return getActiveDownloadIdsForTab(downloads, tabLabel).length > 0;
}

export function filterDownloads(
  downloads: ReadonlyArray<BrowserDownloadItem>,
  filter: DownloadListFilter,
): BrowserDownloadItem[] {
  if (filter === 'all') return [...downloads];
  if (filter === 'active') {
    return downloads.filter((item) => ['requested', 'in_progress', 'paused'].includes(item.status));
  }
  if (filter === 'ready') {
    return downloads.filter((item) => item.status === 'finished' && !item.file_missing);
  }
  return downloads.filter(
    (item) =>
      ['imported', 'failed', 'canceled'].includes(item.status) || isDownloadFileMissing(item),
  );
}

/** Finished-into-library, lost-file, canceled, or failed rows are safe to clear from history UI. */
export function isClearableDownloadItem(item: BrowserDownloadItem): boolean {
  return (
    item.status === 'imported' ||
    item.status === 'canceled' ||
    item.status === 'failed' ||
    isDownloadFileMissing(item)
  );
}

export function resolveDownloadThumbnailSrc(thumbnailPath: string): string {
  return /^https?:\/\//i.test(thumbnailPath) ? thumbnailPath : convertFileSrc(thumbnailPath);
}

export function getDownloadProgress(download: BrowserDownloadItem): number | null {
  if (!download.bytes_total || download.bytes_total <= 0) return null;

  return Math.min(100, Math.round((download.bytes_received / download.bytes_total) * 100));
}

/** Precomputes 1-based FIFO queue positions for all queued downloads. */
export function buildQueuePositionMap(downloads: BrowserDownloadItem[]): Map<string, number> {
  const queuedDownloads = downloads
    .filter((download) => download.status === 'requested')
    .sort((left, right) => left.queue_order - right.queue_order);
  const positions = new Map<string, number>();
  queuedDownloads.forEach((download, index) => {
    positions.set(download.id, index + 1);
  });
  return positions;
}

/** FIFO queue position, calculated from the scheduler's admission order. */
export function getQueuePosition(downloads: BrowserDownloadItem[], id: string): number | null {
  const queuedDownloads = downloads
    .filter((download) => download.status === 'requested')
    .sort((left, right) => left.queue_order - right.queue_order);
  const index = queuedDownloads.findIndex((download) => download.id === id);

  return index === -1 ? null : index + 1;
}

/** Maps persisted backend codes and legacy request text to user-facing copy. */
export function getDownloadFailureMessageKey(errorMessage: string | null): string {
  const normalized = errorMessage?.replace(/^Download failed:\s*/i, '').trim() ?? null;
  switch (normalized) {
    case 'download.timeout':
      return 'downloads.failure.timeout';
    case 'download.offline':
      return 'downloads.failure.offline';
    case 'download.access_denied':
      return 'downloads.failure.access_denied';
    case 'download.link_expired':
      return 'downloads.failure.link_expired';
    case 'download.rate_limited':
      return 'downloads.failure.rate_limited';
    case 'download.not_found':
      return 'downloads.failure.not_found';
    case 'download.server':
      return 'downloads.failure.server';
    case 'download.html_challenge':
      return 'downloads.failure.html_challenge';
    case 'download.blocked_payload':
      return 'downloads.failure.blocked_payload';
    case 'download.blocked_redirect':
      return 'downloads.failure.blocked_redirect';
    case 'download.too_many_redirects':
      return 'downloads.failure.too_many_redirects';
    case 'download.unexpected_encoding':
      return 'downloads.failure.unexpected_encoding';
    case 'download.antivirus_blocked':
    case 'download.missing_staged_file':
      return 'downloads.failure.antivirus_blocked';
    case 'download.file_locked':
      return 'downloads.failure.file_locked';
    case 'download.disk_full':
      return 'downloads.failure.disk_full';
    case 'download.too_large':
      return 'downloads.failure.too_large';
    case 'download.empty_file':
    case 'download.corrupt_archive':
    case 'download.size_mismatch':
      return 'downloads.failure.corrupt_archive';
    default:
      if (normalized?.toLowerCase().includes('timed out')) return 'downloads.failure.timeout';
      if (normalized?.toLowerCase().includes('connect')) return 'downloads.failure.offline';
      return 'downloads.failure.unknown';
  }
}
