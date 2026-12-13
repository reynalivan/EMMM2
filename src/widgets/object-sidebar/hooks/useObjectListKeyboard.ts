import { useCallback, type FocusEvent, type KeyboardEvent } from 'react';
import type { WorkspaceObjectNode } from '@/entities/workspace';
import type { useObjectBulkSelect } from './useObjectBulkSelect';

interface UseObjectListKeyboardInput {
  activePane: string;
  mutationsDisabled: boolean;
  selectedObjectFolderPath: string | null;
  objects: WorkspaceObjectNode[];
  bulkSelect: ReturnType<typeof useObjectBulkSelect>;
  setActivePane: (pane: 'objectList' | 'folderGrid') => void;
  onRequestBulkDelete: () => void;
  handleDeleteObject: (id: string) => void;
}

function isEditableTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) {
    return false;
  }
  if (target.isContentEditable) {
    return true;
  }
  const tag = target.tagName;
  return tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT';
}

export function useObjectListKeyboard({
  activePane,
  mutationsDisabled,
  selectedObjectFolderPath,
  objects,
  bulkSelect,
  setActivePane,
  onRequestBulkDelete,
  handleDeleteObject,
}: UseObjectListKeyboardInput) {
  const onFocus = useCallback(
    (event: FocusEvent<HTMLDivElement>) => {
      if (!event.defaultPrevented) {
        setActivePane('objectList');
      }
    },
    [setActivePane],
  );

  const onKeyDown = useCallback(
    (event: KeyboardEvent<HTMLDivElement>) => {
      if (activePane !== 'objectList' || isEditableTarget(event.target)) {
        return;
      }

      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'a') {
        event.preventDefault();
        bulkSelect.selectAll();
        return;
      }

      if (event.key === 'Escape' && bulkSelect.isAnySelected) {
        event.preventDefault();
        bulkSelect.clearSelection();
        return;
      }

      if (event.key !== 'Delete' || mutationsDisabled) {
        return;
      }

      if (bulkSelect.isAnySelected) {
        event.preventDefault();
        onRequestBulkDelete();
        return;
      }

      if (!selectedObjectFolderPath) {
        return;
      }

      const targetObject = objects.find(
        (object) => object.folder_path === selectedObjectFolderPath,
      );
      if (!targetObject?.is_registered) {
        return;
      }

      event.preventDefault();
      handleDeleteObject(targetObject.id);
    },
    [
      activePane,
      bulkSelect,
      handleDeleteObject,
      mutationsDisabled,
      objects,
      onRequestBulkDelete,
      selectedObjectFolderPath,
    ],
  );

  return { onFocus, onKeyDown };
}
