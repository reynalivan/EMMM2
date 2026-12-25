import { useEffect, useState } from 'react';
import { commands, type PreviewVariantKind } from '@/shared/api/tauri/bindings';
import { getFileUrl } from '@/shared/lib/utils';

/**
 * Resolve a pre-blurred WebP derivative (`censor` = 32 px darkened, `backdrop` = 96 px desaturated)
 * for a mod preview image. Returns `null` on unsupported/demo environments or errors so callers
 * can fall back gracefully to CSS styling.
 */
export async function resolvePreviewVariantUrl(
  gameId: string,
  folderPath: string,
  imagePath: string,
  kind: PreviewVariantKind,
): Promise<string | null> {
  if (typeof commands.getPreviewVariantPath !== 'function') {
    return null;
  }
  try {
    const cachedPath = await commands.getPreviewVariantPath(gameId, folderPath, imagePath, kind);
    return cachedPath ? getFileUrl(cachedPath) : null;
  } catch {
    return null;
  }
}

export function usePreviewVariantUrl(
  gameId: string | null | undefined,
  folderPath: string | null | undefined,
  imagePath: string | null | undefined,
  kind: PreviewVariantKind,
  enabled = true,
): string | null {
  const [url, setUrl] = useState<string | null>(null);

  useEffect(() => {
    if (!enabled || !gameId || !folderPath || !imagePath) {
      setUrl(null);
      return;
    }
    let active = true;
    void resolvePreviewVariantUrl(gameId, folderPath, imagePath, kind).then((resolved) => {
      if (active) setUrl(resolved);
    });
    return () => {
      active = false;
    };
  }, [enabled, gameId, folderPath, imagePath, kind]);

  return url;
}
