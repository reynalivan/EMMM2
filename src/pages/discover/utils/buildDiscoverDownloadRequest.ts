import type {
  DiscoverDownloadRequest,
  DiscoverFileEntryDto,
  DiscoverModDetailDto,
  DiscoverModSummaryDto,
} from '@/shared/api/tauri/bindings';

export function buildDiscoverDownloadRequest(params: {
  gameId: string;
  mod: DiscoverModDetailDto | DiscoverModSummaryDto;
  file: DiscoverFileEntryDto;
  fallbackThumbnailUrl?: string | null;
  preferredObjectId: string | null;
}): DiscoverDownloadRequest {
  const { gameId, mod, file, fallbackThumbnailUrl = null, preferredObjectId } = params;
  return {
    game_id: gameId,
    mod_id: mod.id,
    file_id: file.id,
    download_url: file.download_url,
    file_name: file.file_name,
    mod_name: mod.name,
    author_name: mod.author_name,
    category_name: mod.category_name,
    thumbnail_url: mod.thumbnail_url || fallbackThumbnailUrl || mod.images?.[0] || null,
    preferred_object_id: preferredObjectId,
    file_md5: file.md5,
    date_added: file.date_added || null,
    date_modified: mod.date_modified || null,
    version: mod.version,
    expected_file_size: file.filesize > 0 ? file.filesize : null,
  };
}
