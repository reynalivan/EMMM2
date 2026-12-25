import { ImageOff } from 'lucide-react';
import { type ReactNode, useCallback, useState } from 'react';
import { getFileUrl } from '@/shared/lib/utils';
import { useThumbnail } from '../api/useThumbnail';

interface ModThumbnailProps {
  gameId: string;
  folderPath?: string | null;
  thumbnailSrc?: string | null;
  sizeClassName: string;
  refreshKey?: string | number;
  fallbackIcon?: ReactNode;
}

export function ModThumbnail({
  gameId,
  folderPath,
  thumbnailSrc,
  sizeClassName,
  refreshKey,
  fallbackIcon,
}: ModThumbnailProps) {
  const [failedKey, setFailedKey] = useState<string | null>(null);
  const directSrc = thumbnailSrc ? getFileUrl(thumbnailSrc) : null;
  const directKey = directSrc ? `${directSrc}:${refreshKey ?? 0}` : null;
  const directFailed = Boolean(directKey && failedKey === directKey);
  const shouldResolve = (!directSrc || directFailed) && Boolean(gameId && folderPath?.trim());
  const thumbnail = useThumbnail(gameId, folderPath ?? '', shouldResolve);
  const resolvedSrc = directSrc && !directFailed ? directSrc : (thumbnail.data ?? null);
  const src = resolvedSrc || null;
  const activeKey = src
    ? src === directSrc
      ? directKey
      : `${src}:${refreshKey ?? thumbnail.dataUpdatedAt}`
    : null;
  const isLoading = shouldResolve && thumbnail.isLoading;
  const setImageRef = useCallback((_element: HTMLImageElement | null) => {}, []);

  return (
    <div
      className={`${sizeClassName} shrink-0 overflow-hidden rounded-md bg-base-300/70 flex items-center justify-center`}
      aria-hidden="true"
    >
      {isLoading ? (
        <span className="skeleton h-full w-full bg-base-300" />
      ) : src && failedKey !== activeKey ? (
        <img
          ref={setImageRef}
          src={src}
          alt=""
          loading="lazy"
          decoding="async"
          className="h-full w-full object-cover"
          onError={() => {
            if (activeKey) {
              setFailedKey(activeKey);
            }
          }}
        />
      ) : (
        (fallbackIcon ?? <ImageOff className="h-1/2 w-1/2 text-base-content/25" />)
      )}
    </div>
  );
}
