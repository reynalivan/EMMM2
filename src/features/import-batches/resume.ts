import type { ImportBatch } from '../../shared/api/tauri/bindings.gen';

export function needsSourceAnalysis(batch: ImportBatch): boolean {
  return batch.items.some(
    (item) =>
      item.status === 'discovered' ||
      item.status === 'staged' ||
      (item.status === 'failed' && item.matchCategory === null),
  );
}
