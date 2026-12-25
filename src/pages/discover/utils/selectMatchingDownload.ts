import type { BrowserDownloadDto, DiscoverFileEntryDto } from '@/shared/api/tauri/bindings';

const DOWNLOAD_STATUS_PRIORITY: Record<string, number> = {
  in_progress: 6,
  requested: 5,
  finished: 4,
  imported: 4,
  paused: 3,
  failed: 2,
  canceled: 1,
};

export function selectMatchingDownload(
  downloads: BrowserDownloadDto[],
  file: Pick<DiscoverFileEntryDto, 'download_url' | 'file_name'>,
): BrowserDownloadDto | undefined {
  const matches = downloads.filter(
    (d) => d.source_url === file.download_url || d.filename === file.file_name,
  );
  if (matches.length <= 1) return matches[0];
  return matches.reduce((best, current) => {
    const bestPriority = DOWNLOAD_STATUS_PRIORITY[best.status] ?? 0;
    const currentPriority = DOWNLOAD_STATUS_PRIORITY[current.status] ?? 0;
    if (currentPriority !== bestPriority) {
      return currentPriority > bestPriority ? current : best;
    }
    const bestTime = Date.parse(best.started_at || '') || 0;
    const currentTime = Date.parse(current.started_at || '') || 0;
    return currentTime > bestTime ? current : best;
  });
}
