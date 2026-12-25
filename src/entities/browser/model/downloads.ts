import type { BrowserDownloadDto } from '@/shared/api/tauri/bindings';

export type DownloadStatus =
  'requested' | 'in_progress' | 'paused' | 'finished' | 'failed' | 'canceled' | 'imported';

export type BrowserDownloadItem = Omit<
  BrowserDownloadDto,
  'status' | 'gamebanana_item_id' | 'thumbnail_path' | 'category_name' | 'file_missing'
> & {
  status: DownloadStatus;
  gamebanana_item_id?: number | null;
  thumbnail_path?: string | null;
  category_name?: string | null;
  file_missing?: boolean;
};

export const downloadsQueryKey = (gameId: string | null) => ['browser-downloads', gameId] as const;
