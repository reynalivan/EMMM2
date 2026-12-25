import type { DupInternalAssetGroup } from '@/entities/workspace';
import type { PreviewOptimizePlanDto, TextureBatchPlan } from '@/shared/api/tauri/bindings.gen';

export type OptimizeTaskKey = 'textures' | 'internal' | 'previews';

export const TEXTURE_DIM_OPTIONS = [1024, 2048, 4096] as const;
export const PREVIEW_DIM_OPTIONS = [720, 1024, 1280, 1920, 2560] as const;
export const DEFAULT_TEXTURE_MAX_DIM = 2048;
export const DEFAULT_PREVIEW_MAX_DIM = 1280;

export interface OptimizeSelection {
  textures: boolean;
  internal: boolean;
  previews: boolean;
}

export interface OptimizeScanResults {
  textures?: TextureBatchPlan;
  internal?: DupInternalAssetGroup[];
  previews?: PreviewOptimizePlanDto;
  errors: Partial<Record<OptimizeTaskKey, string>>;
}

export interface FilteredInternalAssets {
  visibleGroups: DupInternalAssetGroup[];
  eligibleGroups: DupInternalAssetGroup[];
  hiddenUnsafeCount: number;
  totalWastedBytes: number;
}

export function filterInternalAssetGroups(
  groups: DupInternalAssetGroup[],
  safeModeActive: boolean,
): FilteredInternalAssets {
  const hiddenUnsafeCount = safeModeActive ? groups.filter((group) => !group.isSafe).length : 0;
  const visibleGroups = safeModeActive ? groups.filter((group) => group.isSafe) : groups;
  const eligibleGroups = visibleGroups.filter(
    (group) => group.canHardlink && group.duplicatePaths.length > 0,
  );
  const totalWastedBytes = visibleGroups.reduce((sum, group) => sum + group.wastedBytes, 0);
  return {
    visibleGroups,
    eligibleGroups,
    hiddenUnsafeCount,
    totalWastedBytes,
  };
}

export function filterActionableTextureEntries(
  plan: TextureBatchPlan | undefined,
  skipLinearMaps: boolean,
) {
  if (!plan) return [];
  return plan.entries.filter(
    (entry) =>
      !entry.skip_reason &&
      entry.target_width &&
      entry.target_height &&
      !(skipLinearMaps && entry.linear_warning),
  );
}

export function sumActionableTextureBytes(
  plan: TextureBatchPlan | undefined,
  skipLinearMaps = true,
): number {
  return filterActionableTextureEntries(plan, skipLinearMaps).reduce(
    (sum, entry) => sum + entry.file_size_bytes,
    0,
  );
}

export function countActionableTextures(
  plan: TextureBatchPlan | undefined,
  skipLinearMaps = true,
): number {
  return filterActionableTextureEntries(plan, skipLinearMaps).length;
}

/**
 * Safe sequential execution order:
 * 1. Shrink DDS first (atomic temp rename breaks existing hardlinks).
 * 2. Share identical internal assets (re-scanned if DDS resized).
 * 3. Compress previews last (independent UI image files).
 */
export function buildExecutionOrder(
  selection: OptimizeSelection,
  results: OptimizeScanResults,
  safeModeActive: boolean,
  skipLinearMaps = true,
): OptimizeTaskKey[] {
  const steps: OptimizeTaskKey[] = [];
  if (selection.textures && countActionableTextures(results.textures, skipLinearMaps) > 0) {
    steps.push('textures');
  }
  if (selection.internal && results.internal) {
    const { eligibleGroups } = filterInternalAssetGroups(results.internal, safeModeActive);
    if (eligibleGroups.length > 0) {
      steps.push('internal');
    }
  }
  if (selection.previews && (results.previews?.total_candidates ?? 0) > 0) {
    steps.push('previews');
  }
  return steps;
}

export function countActionableOptimizeItems(
  selection: OptimizeSelection,
  results: OptimizeScanResults,
  safeModeActive: boolean,
  skipLinearMaps = true,
): number {
  let count = 0;
  if (selection.textures && results.textures) {
    count += countActionableTextures(results.textures, skipLinearMaps);
  }
  if (selection.internal && results.internal) {
    count += filterInternalAssetGroups(results.internal, safeModeActive).eligibleGroups.length;
  }
  if (selection.previews && results.previews) {
    count += results.previews.total_candidates;
  }
  return count;
}
