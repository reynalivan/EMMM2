import { useEffect } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import i18next from 'i18next';
import { useAppStore } from '@/app/store';
import { commands } from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { isEditableTarget } from '@/shared/lib/isEditableTarget';
import { toast } from '@/shared/ui/toast';
import { executeSafeRedo, executeSafeUndo, HISTORY_ENABLED_VIEWS } from './quickUndo';

function hasOpenModal(): boolean {
  return document.querySelector('[role="dialog"][aria-modal="true"]') !== null;
}

/**
 * Guarded Ctrl+Z / Cmd+Z shortcut active across History-enabled workspace views.
 * Ignores text inputs, contenteditable elements, and open modal dialogs.
 */
export function useQuickUndoShortcut(enabled: boolean): void {
  const queryClient = useQueryClient();

  useEffect(() => {
    if (!enabled) return;

    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.defaultPrevented) return;
      if (!(event.ctrlKey || event.metaKey) || event.altKey) return;
      const key = event.key.toLowerCase();
      const isUndo = key === 'z' && !event.shiftKey;
      const isRedo = (key === 'z' && event.shiftKey) || (key === 'y' && !event.shiftKey);
      if (!isUndo && !isRedo) return;
      if (isEditableTarget(event.target) || hasOpenModal()) return;

      const state = useAppStore.getState();
      if (!HISTORY_ENABLED_VIEWS.has(state.workspaceView) || !state.activeGameId) return;

      event.preventDefault();
      const gameId = state.activeGameId;

      void (async () => {
        try {
          if (isRedo) {
            const page = await commands.listActionHistory({
              game_id: gameId,
              category: null,
              search: null,
              only_undoable: false,
              only_redoable: true,
              limit: 1,
              offset: 0,
            });
            const latest = page.items[0];
            if (!latest) return;

            const outcome = await executeSafeRedo(queryClient, latest.id);
            if (outcome.status === 'needs_review') {
              toast.warning(
                i18next.t('history:activity.redo_needs_review', {
                  defaultValue: 'Last undone action cannot be redone automatically.',
                }),
              );
              state.setWorkspaceView('history');
            }
            return;
          }

          const page = await commands.listActionHistory({
            game_id: gameId,
            category: null,
            search: null,
            only_undoable: true,
            limit: 1,
            offset: 0,
          });
          const latest = page.items[0];
          if (!latest) return;

          const outcome = await executeSafeUndo(queryClient, latest.id);
          if (outcome.status === 'needs_review') {
            toast.warning(
              i18next.t('history:activity.undo_needs_review', {
                defaultValue: 'Last action needs review in History before undoing.',
              }),
            );
            state.setWorkspaceView('history');
          }
        } catch (error: unknown) {
          toast.error(
            i18next.t(isRedo ? 'history:activity.redo_failed' : 'history:activity.undo_failed', {
              error: formatAppError(error),
              defaultValue: `${isRedo ? 'Redo' : 'Undo'} failed: ${formatAppError(error)}`,
            }),
          );
        }
      })();
    };

    window.addEventListener('keydown', handleKeyDown);
    return () => window.removeEventListener('keydown', handleKeyDown);
  }, [enabled, queryClient]);
}
