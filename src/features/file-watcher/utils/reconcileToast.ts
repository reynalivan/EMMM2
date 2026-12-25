import i18next from 'i18next';
import type { DiskReconcileResult } from '../../../shared/api/tauri/bindings';
import { formatCollectionReferenceImpact } from '@/features/workspace-runtime/@x/file-watcher';
import { toast } from '@/shared/ui/toast';

const TOAST_SAMPLE_LIMIT = 2;
const COALESCE_WINDOW_MS = 6_000;

interface CoalescedExternalChange {
  gameId: string;
  at: number;
  objectCount: number;
  modCount: number;
  objectNames: string[];
  modNames: string[];
  collectionImpact: string | null;
}

let pendingExternalChange: CoalescedExternalChange | null = null;

export function resetExternalChangeToastState(): void {
  pendingExternalChange = null;
}

function mergeUniqueNames(existing: string[], incoming: string[]): string[] {
  const merged = [...existing];
  for (const name of incoming) {
    if (!merged.includes(name)) {
      merged.push(name);
    }
  }
  return merged;
}

function totalChangeCount(counts: {
  added: number;
  removed: number;
  renamed: number;
  modified: number;
}): number {
  return counts.added + counts.removed + counts.renamed + counts.modified;
}

function formatToastNames(names: string[]): string {
  if (names.length === 0) {
    return '';
  }

  if (names.length <= TOAST_SAMPLE_LIMIT) {
    return names.join(', ');
  }

  const remaining = names.length - TOAST_SAMPLE_LIMIT;
  return `${names.slice(0, TOAST_SAMPLE_LIMIT).join(', ')}, ${i18next.t('common:watcher.toast.more_others', { count: remaining, defaultValue: `+${remaining} others` })}`;
}

export function maybeShowExternalChangeToast(result: DiskReconcileResult): void {
  if (
    result.reason === 'StartupBoot' ||
    result.reason === 'InternalMutation' ||
    result.reason === 'OnboardingCompleted' ||
    result.reason === 'GameSwitched' ||
    result.reason === 'ManualRepair' ||
    !result.change_summary.has_user_visible_changes
  ) {
    return;
  }

  const objectCount = totalChangeCount(result.change_summary.object_changes);
  const modCount = totalChangeCount(result.change_summary.mod_changes);
  const collectionImpactMessage = formatCollectionReferenceImpact(
    result.collection_reference_impact,
  );
  const now = Date.now();
  const canCoalesce =
    pendingExternalChange !== null &&
    pendingExternalChange.gameId === result.game_id &&
    now - pendingExternalChange.at <= COALESCE_WINDOW_MS;
  const accumulated: CoalescedExternalChange =
    canCoalesce && pendingExternalChange
      ? {
          gameId: result.game_id,
          at: now,
          objectCount: pendingExternalChange.objectCount + objectCount,
          modCount: pendingExternalChange.modCount + modCount,
          objectNames: mergeUniqueNames(
            pendingExternalChange.objectNames,
            result.change_summary.object_sample_names,
          ),
          modNames: mergeUniqueNames(
            pendingExternalChange.modNames,
            result.change_summary.mod_sample_names,
          ),
          collectionImpact: collectionImpactMessage || pendingExternalChange.collectionImpact,
        }
      : {
          gameId: result.game_id,
          at: now,
          objectCount,
          modCount,
          objectNames: [...result.change_summary.object_sample_names],
          modNames: [...result.change_summary.mod_sample_names],
          collectionImpact: collectionImpactMessage || null,
        };
  pendingExternalChange = accumulated;

  const messages: string[] = [];

  if (accumulated.objectCount > 0) {
    const names = formatToastNames(accumulated.objectNames);
    messages.push(
      names
        ? i18next.t('common:watcher.toast.object_changes', {
            count: accumulated.objectCount,
            names,
          })
        : i18next.t('common:watcher.toast.object_changes_detected', {
            count: accumulated.objectCount,
          }),
    );
  }

  if (accumulated.modCount > 0) {
    const names = formatToastNames(accumulated.modNames);
    messages.push(
      names
        ? i18next.t('common:watcher.toast.mod_changes', { count: accumulated.modCount, names })
        : i18next.t('common:watcher.toast.mod_changes_detected', { count: accumulated.modCount }),
    );
  }

  if (accumulated.collectionImpact) {
    messages.push(accumulated.collectionImpact);
  }

  if (messages.length > 0) {
    toast.upsert(`watcher-external-changes:${result.game_id}`, 'info', messages.join(' | '), 5000);
  }
}
