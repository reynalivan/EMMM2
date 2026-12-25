import { commands, type BundleFolderClassificationDto } from '@/shared/api/tauri/bindings';

/**
 * Classify folders inside a staged import or update bundle to distinguish
 * standalone mods from shared 3DMigoto frameworks/libraries.
 */
export async function classifyBundleFrameworksForGame(
  gameId: string,
  bundlePaths: string[],
): Promise<BundleFolderClassificationDto[]> {
  if (!gameId || bundlePaths.length === 0) {
    return [];
  }
  if (typeof commands.classifyBundleFrameworks !== 'function') {
    return [];
  }
  return commands.classifyBundleFrameworks(gameId, bundlePaths);
}

export type { BundleFolderClassificationDto };
