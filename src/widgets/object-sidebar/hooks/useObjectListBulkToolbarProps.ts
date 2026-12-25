import { useMemo } from 'react';
import { formatAppError } from '@/shared/lib/appError';
import { toast } from '@/shared/ui/toast';
import type { useObjectBulkSelect } from './useObjectBulkSelect';

interface BulkTagModalState {
  open: boolean;
  mode: 'add' | 'remove';
}

interface UseObjectListBulkToolbarPropsInput {
  mutationsDisabled: boolean;
  switchDisabled: boolean;
  bulkSelect: ReturnType<typeof useObjectBulkSelect>;
  setBulkTagModal: (state: BulkTagModalState) => void;
  handleBulkDelete: (ids: Set<string>) => Promise<void>;
  handleBulkPin: (ids: Set<string>, pin: boolean) => Promise<void>;
  handleBulkEnable: (ids: Set<string>) => Promise<void>;
  handleBulkDisable: (ids: Set<string>) => Promise<void>;
  handleBulkClassifyAndMatch: (ids: Set<string>) => Promise<void>;
  handleBulkFavorite: (ids: Set<string>, favorite: boolean) => Promise<void>;
  handleBulkSafe: (ids: Set<string>, safe: boolean) => Promise<void>;
}

export function useObjectListBulkToolbarProps({
  mutationsDisabled,
  switchDisabled,
  bulkSelect,
  setBulkTagModal,
  handleBulkDelete,
  handleBulkPin,
  handleBulkEnable,
  handleBulkDisable,
  handleBulkClassifyAndMatch,
  handleBulkFavorite,
  handleBulkSafe,
}: UseObjectListBulkToolbarPropsInput) {
  return useMemo(() => {
    // Every bulk action is "skip while disabled, run on the selection, then clear".
    const run =
      <TArgs extends unknown[]>(
        action: (ids: Set<string>, ...args: TArgs) => Promise<void>,
        disabled = mutationsDisabled,
      ) =>
      (...args: TArgs): void => {
        if (disabled) {
          return;
        }

        // The selection is kept on failure so the user can retry the same action.
        void action(bulkSelect.selectedIds, ...args)
          .then(bulkSelect.clearSelection)
          .catch((error: unknown) => {
            toast.error(formatAppError(error));
          });
      };

    const openTagModal = (mode: BulkTagModalState['mode']) => () => {
      if (!mutationsDisabled) {
        setBulkTagModal({ open: true, mode });
      }
    };

    return {
      isAnySelected: bulkSelect.isAnySelected,
      selectionCount: bulkSelect.selectionCount,
      mutationsDisabled,
      toggleDisabled: switchDisabled,
      onDelete: run(handleBulkDelete),
      onPin: run(handleBulkPin),
      onEnable: run(handleBulkEnable, switchDisabled),
      onDisable: run(handleBulkDisable, switchDisabled),
      onAddTags: openTagModal('add'),
      onRemoveTags: openTagModal('remove'),
      onClassifyMatch: run(handleBulkClassifyAndMatch),
      onFavorite: run(handleBulkFavorite),
      onMarkSafe: run(handleBulkSafe),
      onClear: bulkSelect.clearSelection,
    };
  }, [
    bulkSelect.isAnySelected,
    bulkSelect.selectionCount,
    bulkSelect.selectedIds,
    bulkSelect.clearSelection,
    handleBulkDelete,
    handleBulkPin,
    handleBulkEnable,
    handleBulkDisable,
    handleBulkClassifyAndMatch,
    handleBulkFavorite,
    handleBulkSafe,
    mutationsDisabled,
    switchDisabled,
    setBulkTagModal,
  ]);
}
