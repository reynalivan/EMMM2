import type { QueryClient } from '@tanstack/react-query';
import i18next from 'i18next';
import {
  commands,
  type HistoryCategory,
  type UndoExecutionOptions,
  type UndoPreviewReport,
} from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { publishQueryScopes } from '@/shared/lib/queryRefresh';
import { toast } from '@/shared/ui/toast';

/** Workspace views where the History popover and guarded Ctrl+Z undo shortcut are active. */
export const HISTORY_ENABLED_VIEWS: ReadonlySet<string> = new Set([
  'dashboard',
  'mods',
  'mod-inbox',
  'collections',
  'diagnostics',
  'settings',
]);

export function isCleanSingleUndo(preview: UndoPreviewReport): boolean {
  return (
    preview.can_undo &&
    preview.blockers.length === 0 &&
    preview.warnings.length === 0 &&
    !preview.has_recycle_bin_missing &&
    preview.safe_mode_blocked_count === 0
  );
}

export async function refreshAfterHistoryUndo(queryClient: QueryClient): Promise<void> {
  await publishQueryScopes(
    queryClient,
    ['workspaceViewModel', 'objectRows', 'objectCounts', 'collections', 'dashboard'],
    'active',
  );
}

export interface ExecuteSafeUndoResult {
  status: 'undone' | 'needs_review' | 'failed';
}

export interface ExecuteSafeRedoResult {
  status: 'redone' | 'needs_review' | 'failed';
}

function tr(key: string, fallback: string, opts?: Record<string, unknown>): string {
  return i18next.t(key, { ...opts, defaultValue: fallback }) || fallback;
}

/**
 * Runs a dry-run preview before redoing an undone action. Executes immediately if clean,
 * otherwise returns `'needs_review'` so callers can inform the user.
 */
export async function executeSafeRedo(
  queryClient: QueryClient,
  historyId: string,
  options: UndoExecutionOptions = { allow_partial: false, skip_missing_recycle_bin: false },
  skipPreview = false,
): Promise<ExecuteSafeRedoResult> {
  try {
    if (!skipPreview) {
      const preview = await commands.previewRedoHistoryAction(historyId);
      if (!isCleanSingleUndo(preview)) {
        return { status: 'needs_review' };
      }
    }
    const result = await commands.redoHistoryAction(historyId, options);
    toast.success(
      tr('history:activity.redo_success', `Redid ${result.reverted_count} item(s).`, {
        count: result.reverted_count,
      }),
    );
    if (result.sync_warning) {
      toast.warning(result.sync_warning);
    }
    result.warnings?.forEach((w) => toast.warning(w));
    await refreshAfterHistoryUndo(queryClient);
    return { status: 'redone' };
  } catch (error: unknown) {
    toast.error(
      tr('history:activity.redo_failed', `Redo failed: ${formatAppError(error)}`, {
        error: formatAppError(error),
      }),
    );
    return { status: 'failed' };
  }
}

/**
 * Runs a dry-run preview before undoing a single action. Executes immediately if clean,
 * otherwise returns `'needs_review'` so callers can route the user to full History preview.
 */
export async function executeSafeUndo(
  queryClient: QueryClient,
  historyId: string,
  options: UndoExecutionOptions = { allow_partial: false, skip_missing_recycle_bin: false },
  skipPreview = false,
): Promise<ExecuteSafeUndoResult> {
  try {
    if (!skipPreview) {
      const preview = await commands.previewUndoHistoryAction(historyId);
      if (!isCleanSingleUndo(preview)) {
        return { status: 'needs_review' };
      }
    }
    const result = await commands.undoHistoryAction(historyId, options);
    toast.withAction(
      'success',
      tr('history:activity.undo_success', `Reverted ${result.reverted_count} item(s).`, {
        count: result.reverted_count,
      }),
      {
        label: tr('history:actions.redo', 'Redo'),
        onClick: () => {
          void executeSafeRedo(queryClient, historyId).then((outcome) => {
            if (outcome.status === 'needs_review') {
              toast.warning(
                tr(
                  'history:activity.redo_needs_review',
                  'Last undone action cannot be redone automatically.',
                ),
              );
            }
          });
        },
      },
      6000,
    );
    if (result.sync_warning) {
      toast.warning(result.sync_warning);
    }
    result.warnings?.forEach((w) => toast.warning(w));
    await refreshAfterHistoryUndo(queryClient);
    return { status: 'undone' };
  } catch (error: unknown) {
    toast.error(
      tr('history:activity.undo_failed', `Undo failed: ${formatAppError(error)}`, {
        error: formatAppError(error),
      }),
    );
    return { status: 'failed' };
  }
}

/** Opens the Windows Recycle Bin with consistent error toast feedback. */
export function openRecycleBinSafe(): void {
  void commands.openRecycleBin().catch((error: unknown) => {
    toast.error(formatAppError(error));
  });
}

/**
 * Offer a quick Undo toast for the latest undoable entry matching `category`.
 * Fail-open: never blocks or fails the originating mutation if history lookup fails.
 */
export async function offerQuickUndoToast(
  queryClient: QueryClient,
  gameId: string,
  category: HistoryCategory,
  message: string,
  historyId?: string | null,
): Promise<void> {
  try {
    let targetId = historyId ?? null;
    if (!targetId) {
      const page = await commands.listActionHistory({
        game_id: gameId,
        category,
        search: null,
        only_undoable: true,
        limit: 1,
        offset: 0,
      });
      const latest = page.items[0];
      if (!latest || !latest.can_undo) return;
      targetId = latest.id;
    }

    toast.withAction(
      'info',
      message,
      {
        label: tr('history:actions.undo', 'Undo'),
        onClick: () => {
          void executeSafeUndo(queryClient, targetId).then((outcome) => {
            if (outcome.status === 'needs_review') {
              toast.warning(
                tr(
                  'history:activity.undo_needs_review',
                  'Please review this change in History before undoing.',
                ),
              );
            }
          });
        },
      },
      6000,
    );
  } catch {
    // Fail-open: quick undo toast is advisory only.
  }
}
