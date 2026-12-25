import type { ThumbnailCrop } from '@/shared/api/tauri/bindings';

export interface BatchCropItem {
  id: string;
  label: string;
  imageUrl: string;
  targetAspectRatio: number;
  initialCrop?: ThumbnailCrop;
}

export type BatchCropDecisionStatus = 'pending' | 'adjusted' | 'skipped' | 'deleted';

export interface BatchCropDecision {
  id: string;
  status: BatchCropDecisionStatus;
  crop: ThumbnailCrop;
}

export const DEFAULT_BATCH_CROP: ThumbnailCrop = { x: 0.5, y: 0.5, scale: 1 };

export function createInitialBatchDecisions(
  items: BatchCropItem[],
): Record<string, BatchCropDecision> {
  const out: Record<string, BatchCropDecision> = {};
  for (const item of items) {
    out[item.id] = {
      id: item.id,
      status: 'pending',
      crop: item.initialCrop ?? DEFAULT_BATCH_CROP,
    };
  }
  return out;
}
