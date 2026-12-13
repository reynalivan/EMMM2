/**
 * useObjectBulkActions — multi-selection operations for ObjectList.
 *
 * Every handler takes the selected id set, walks it, then reports one summary
 * toast. Name formatting and tag parsing live in utils/bulkSummary.
 */

import { formatAppError } from '../../../shared/lib/appError';
import { useState, useCallback } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { commands, sparse } from '../../../shared/api/tauri/bindings';
import type { BulkResult } from '../../../shared/api/tauri/bindings.gen';
import { toast } from '@/shared/ui/toast';
import { useActiveGame } from '@/entities/game';
import { useTranslation } from 'react-i18next';
import { publishRuntimeDescriptor } from '@/shared/lib/queryRefresh';
import {
  buildRuntimeMutationDescriptor,
  runObjectBatchMutation,
  type RuntimeMutationClass,
  useDeleteObject,
} from '@/features/workspace-runtime';
import { runBulkClassifyAndMatch } from '../utils/runBulkClassifyAndMatch';
import { parseTagList } from '../utils/bulkSummary';
import {
  formatBulkFailureMessage,
  type BulkFailureActionKey,
} from '../../../shared/lib/hooks/bulkToastMessages';
import {
  reportBulkOutcome,
  runPerId,
  summarizeObjectSelection,
  type BulkDeps,
  type BulkOutcome,
} from './objectBulkHelpers';
import { useObjectBulkSwitch } from './useObjectBulkSwitch';
import { notifyCommittedMutationSyncWarning } from '../../../shared/lib/committedMutationWarning';
import { useAppStore } from '@/app/store';

export function useObjectBulkActions({ objects }: BulkDeps) {
  const { t } = useTranslation(['objects', 'common']);
  const { activeGame } = useActiveGame();
  const queryClient = useQueryClient();
  // The batch owns the single trailing refresh; per-item mutation callbacks
  // must not refetch the list after every successful delete.
  const deleteObjectMutation = useDeleteObject({ publishOnSuccess: false });
  const { isBulkSwitchPending, handleBulkEnable, handleBulkDisable } = useObjectBulkSwitch(objects);

  const [bulkTagModal, setBulkTagModal] = useState<{
    open: boolean;
    mode: 'add' | 'remove';
  }>({ open: false, mode: 'add' });

  const summarizeSelection = useCallback(
    (ids: Set<string>) => summarizeObjectSelection(ids, objects, t),
    [objects, t],
  );

  const reportOutcome = useCallback(
    (outcome: BulkOutcome, successMessage: string, verb: string) =>
      reportBulkOutcome(outcome, successMessage, verb, t),
    [t],
  );

  const refreshObjectRows = useCallback(
    () =>
      publishRuntimeDescriptor(queryClient, buildRuntimeMutationDescriptor('objectRows'), 'active'),
    [queryClient],
  );

  const handleBulkDelete = useCallback(
    async (ids: Set<string>) => {
      const outcome = await runPerId(ids, async (id) => {
        if (!activeGame) throw new Error('No active game');
        await deleteObjectMutation.mutateAsync({ id, force: false });
      });
      await refreshObjectRows();

      reportOutcome(
        outcome,
        t('objects:delete_dialog.success_bulk', { name: summarizeSelection(ids) }),
        'Deleted',
      );
    },
    [activeGame, deleteObjectMutation, refreshObjectRows, reportOutcome, summarizeSelection, t],
  );

  const handleBulkPin = useCallback(
    async (ids: Set<string>, pin: boolean) => {
      let outcome: BulkOutcome = { success: 0, failed: 0 };

      await runObjectBatchMutation({
        queryClient,
        // Tally per id rather than throwing: the trailing refresh must still run
        // so the pins that did land become visible; a partial failure only needs
        // to be reported.
        mutation: async () => {
          outcome = await runPerId(ids, (id) => commands.pinObject(id, pin));
        },
      });

      const action = pin ? t('objects:bulk.pinned') : t('objects:bulk.unpinned');
      reportOutcome(outcome, `${action} ${summarizeSelection(ids)}`, pin ? 'Pinned' : 'Unpinned');
    },
    [queryClient, reportOutcome, summarizeSelection, t],
  );

  const applyBulkTags = useCallback(
    async (ids: Set<string>, transform: (existing: string[]) => string[]) => {
      const outcome = await runPerId(ids, async (id) => {
        const obj = objects.find((o) => o.id === id);
        if (!obj) throw new Error(`Object ${id} is no longer in the list`);

        await commands.updateObjectCmd(id, sparse({ tags: transform(parseTagList(obj.tags)) }));
      });
      await refreshObjectRows();

      return outcome;
    },
    [objects, refreshObjectRows],
  );

  const handleBulkAddTags = useCallback(
    async (ids: Set<string>, tagsToAdd: string[]) => {
      const outcome = await applyBulkTags(ids, (existing) => [
        ...new Set([...existing, ...tagsToAdd]),
      ]);

      reportOutcome(
        outcome,
        t('objects:toasts.tags_added', {
          count: tagsToAdd.length,
          items: summarizeSelection(ids),
        }),
        'Tagged',
      );
    },
    [applyBulkTags, reportOutcome, summarizeSelection, t],
  );

  const handleBulkRemoveTags = useCallback(
    async (ids: Set<string>, tagsToRemove: string[]) => {
      const removeSet = new Set(tagsToRemove);
      const outcome = await applyBulkTags(ids, (existing) =>
        existing.filter((tag) => !removeSet.has(tag)),
      );

      reportOutcome(
        outcome,
        t('objects:toasts.tags_removed', {
          count: tagsToRemove.length,
          items: summarizeSelection(ids),
        }),
        'Untagged',
      );
    },
    [applyBulkTags, reportOutcome, summarizeSelection, t],
  );

  const handleBulkClassifyAndMatch = useCallback(
    async (ids: Set<string>) => {
      await runBulkClassifyAndMatch({
        ids,
        activeGame,
        t,
      });
    },
    [activeGame, t],
  );

  /** Run a bulk folder-path command, refresh the rows, and report the outcome. */
  const runBulkFolderCommand = useCallback(
    async (
      ids: Set<string>,
      run: (gameId: string, paths: string[]) => Promise<BulkResult>,
      successKey: string,
      failureAction: BulkFailureActionKey,
      mutationClass: RuntimeMutationClass = 'objectRows',
    ) => {
      if (!activeGame) return;
      const gameId = activeGame.id;
      const paths = objects.filter((o) => ids.has(o.id)).map((o) => o.folder_path);
      if (paths.length === 0) return;
      try {
        const result = await run(gameId, paths);
        if (useAppStore.getState().activeGameId !== gameId) return;
        let refreshFailed = false;
        try {
          await publishRuntimeDescriptor(
            queryClient,
            buildRuntimeMutationDescriptor(mutationClass),
            'active',
          );
        } catch {
          refreshFailed = true;
        }
        if (useAppStore.getState().activeGameId !== gameId) return;
        if (result.success.length > 0) {
          toast.success(t(successKey, { count: result.success.length }));
        }
        if (result.failures.length > 0) {
          toast.error(formatBulkFailureMessage(result.failures, failureAction));
        }
        notifyCommittedMutationSyncWarning(result);
        if (refreshFailed && !result.sync_warning) {
          toast.warning(t('common:reconcile.runtime_effects_pending'));
        }
      } catch (e) {
        if (useAppStore.getState().activeGameId !== gameId) return;
        toast.error(t('objects:edit_modal.error_message', { error: formatAppError(e) }));
      }
    },
    [activeGame, objects, queryClient, t],
  );

  const handleBulkFavorite = useCallback(
    (ids: Set<string>, favorite: boolean) =>
      runBulkFolderCommand(
        ids,
        (gameId, paths) => commands.bulkToggleFavorite(gameId, paths, favorite),
        favorite ? 'objects:toasts.favorite_added_other' : 'objects:toasts.favorite_removed_other',
        'favorite',
      ),
    [runBulkFolderCommand],
  );

  const handleBulkSafe = useCallback(
    (ids: Set<string>, safe: boolean) =>
      runBulkFolderCommand(
        ids,
        (gameId, paths) => commands.bulkSetModSafety(gameId, paths, safe),
        safe ? 'objects:toasts.mark_safe' : 'objects:toasts.mark_unsafe',
        'safety',
        'safetyClassification',
      ),
    [runBulkFolderCommand],
  );

  return {
    bulkTagModal,
    setBulkTagModal,
    isBulkSwitchPending,
    handleBulkDelete,
    handleBulkPin,
    handleBulkEnable,
    handleBulkDisable,
    handleBulkAddTags,
    handleBulkRemoveTags,
    handleBulkClassifyAndMatch,
    handleBulkFavorite,
    handleBulkSafe,
  };
}
