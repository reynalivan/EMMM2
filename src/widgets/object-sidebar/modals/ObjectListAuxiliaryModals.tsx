import { useMemo } from 'react';
import { useTranslation } from 'react-i18next';
import { parseTagList } from '../utils/bulkSummary';
import { BulkTagModal } from '@/features/mod-runtime';
import ConfirmDialog from '@/shared/ui/components/ui/ConfirmDialog';
import type { WorkspaceObjectNode } from '@/entities/workspace';

interface Props {
  objects: WorkspaceObjectNode[];
  bulkTagModal: { open: boolean; mode: 'add' | 'remove' };
  bulkDeleteConfirmOpen?: boolean;
  selectedIds: Set<string>;
  onBulkAddTags: (ids: Set<string>, tags: string[]) => Promise<void>;
  onBulkRemoveTags: (ids: Set<string>, tags: string[]) => Promise<void>;
  onConfirmBulkDelete?: () => void;
  onCancelBulkDelete?: () => void;
  onCloseBulkTagModal: () => void;
  onClearBulkSelection: () => void;
}

export default function ObjectListAuxiliaryModals({
  objects,
  bulkTagModal,
  bulkDeleteConfirmOpen = false,
  selectedIds,
  onBulkAddTags,
  onBulkRemoveTags,
  onConfirmBulkDelete,
  onCancelBulkDelete,
  onCloseBulkTagModal,
  onClearBulkSelection,
}: Props) {
  const { t } = useTranslation(['objects', 'common']);
  const existingTags = useMemo(() => {
    if (!bulkTagModal.open || selectedIds.size === 0) {
      return [];
    }
    const byId = new Map(objects.map((object) => [object.id, object]));
    return [...selectedIds].flatMap((id) => parseTagList(byId.get(id)?.tags));
  }, [bulkTagModal.open, objects, selectedIds]);

  return (
    <>
      <BulkTagModal
        open={bulkTagModal.open}
        mode={bulkTagModal.mode}
        existingTags={existingTags}
        onSubmit={(tags) => {
          const operation =
            bulkTagModal.mode === 'add'
              ? onBulkAddTags(selectedIds, tags)
              : onBulkRemoveTags(selectedIds, tags);
          void operation.then(onClearBulkSelection).catch(() => undefined);
        }}
        onClose={onCloseBulkTagModal}
      />
      <ConfirmDialog
        open={bulkDeleteConfirmOpen}
        title={t('delete_dialog.title_object')}
        message={t('delete_dialog.message_object', { name: `${selectedIds.size}` })}
        confirmLabel={t('delete_dialog.confirm')}
        cancelLabel={t('common:actions.cancel')}
        danger
        onConfirm={() => onConfirmBulkDelete?.()}
        onCancel={() => onCancelBulkDelete?.()}
      />
    </>
  );
}
