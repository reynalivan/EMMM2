import { canonicalPathKey, identityPathKey } from '@/shared/lib/pathKey';

export const thumbnailKeys = {
  all: ['thumbnails'] as const,
  folder: (folderPath: string, gameId?: string) =>
    [
      ...thumbnailKeys.all,
      canonicalPathKey(folderPath) ?? folderPath,
      ...(gameId ? [gameId] : []),
    ] as const,
};

export const detailsKeys = {
  all: ['details'] as const,
  iniDocuments: (folderPath: string, gameId?: string) =>
    [
      ...detailsKeys.all,
      'ini-documents',
      canonicalPathKey(folderPath) ?? folderPath,
      ...(gameId ? [gameId] : []),
    ] as const,
  previewImages: (folderPath: string, gameId?: string) =>
    [
      ...detailsKeys.all,
      'preview-images',
      canonicalPathKey(folderPath) ?? folderPath,
      ...(gameId ? [gameId] : []),
    ] as const,
};

export function folderThumbnailInvalidationKeys(folderPath: string, gameId?: string) {
  return [
    thumbnailKeys.folder(folderPath, gameId),
    detailsKeys.previewImages(folderPath, gameId),
  ] as const;
}

export const modHealthKeys = {
  all: ['mod-health'] as const,
  report: (gameId: string, folderPath: string) =>
    [...modHealthKeys.all, 'report', gameId, identityPathKey(folderPath) ?? folderPath] as const,
  viewerSnapshots: () => [...modHealthKeys.all, 'viewer-snapshots'] as const,
  viewerReview: (gameId: string, folderPath: string) =>
    [
      ...modHealthKeys.all,
      'viewer-review',
      gameId,
      identityPathKey(folderPath) ?? folderPath,
    ] as const,
};
