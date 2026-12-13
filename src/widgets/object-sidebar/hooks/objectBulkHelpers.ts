import type { WorkspaceObjectNode } from '@/entities/workspace';
import type { TFunction } from 'i18next';
import { toast } from '@/shared/ui/toast';
import { resolveObjectNames } from '../utils/bulkSummary';
import { truncateNameList } from '../../../shared/lib/hooks/bulkToastMessages';

export interface BulkDeps {
  objects: WorkspaceObjectNode[];
}

export type BulkOutcome = { success: number; failed: number };

export interface GameSwitchDrain {
  pendingTargets: Map<string, { enable: boolean; revision: number }>;
  promise: Promise<void> | null;
}

/**
 * Walk `ids` and run `op` on each, counting outcomes instead of aborting.
 *
 * Per-item failures are logged and tallied rather than swallowed, so callers can
 * report what actually happened. Handlers here used to discard the error and
 * then unconditionally claim success.
 */
export async function runPerId(
  ids: Set<string>,
  op: (id: string) => Promise<void>,
): Promise<BulkOutcome> {
  let success = 0;
  let failed = 0;

  for (const id of ids) {
    try {
      await op(id);
      success += 1;
    } catch (error) {
      console.error('Bulk operation failed for', id, error);
      failed += 1;
    }
  }

  return { success, failed };
}

export function summarizeObjectSelection(
  ids: Set<string>,
  objects: WorkspaceObjectNode[],
  t: TFunction<['objects', 'common']>,
): string {
  return truncateNameList(resolveObjectNames(ids, objects), (extra) =>
    t('objects:bulk.more_others', { count: extra }),
  );
}

/** Success toast only when nothing failed; otherwise name the counts. */
export function reportBulkOutcome(
  outcome: BulkOutcome,
  successMessage: string,
  verb: string,
  t: TFunction<['objects', 'common']>,
): void {
  if (outcome.failed === 0) {
    toast.success(successMessage);
    return;
  }

  toast.error(
    t('objects:edit_modal.error_message', {
      error: `${verb} ${outcome.success}, failed ${outcome.failed}`,
    }),
  );
}
