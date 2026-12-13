import { renderHook } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import type { KeyboardEvent } from 'react';
import type { WorkspaceObjectNode } from '@/entities/workspace';
import { useObjectListKeyboard } from './useObjectListKeyboard';

function makeBulkSelect(isAnySelected: boolean) {
  return {
    selectedIds: new Set(isAnySelected ? ['obj-1'] : []),
    isAnySelected,
    selectionCount: isAnySelected ? 1 : 0,
    isSelected: vi.fn(),
    toggleSelection: vi.fn(),
    selectAll: vi.fn(),
    clearSelection: vi.fn(),
  };
}

describe('useObjectListKeyboard', () => {
  const objects = [
    {
      id: 'obj-1',
      name: 'Amber',
      folder_path: 'Amber',
      is_registered: true,
    } as WorkspaceObjectNode,
  ];

  it('ignores Ctrl+A and Delete when the event target is an editable input', () => {
    const bulkSelect = makeBulkSelect(true);
    const onRequestBulkDelete = vi.fn();
    const handleDeleteObject = vi.fn();
    const { result } = renderHook(() =>
      useObjectListKeyboard({
        activePane: 'objectList',
        mutationsDisabled: false,
        selectedObjectFolderPath: 'Amber',
        objects,
        bulkSelect,
        setActivePane: vi.fn(),
        onRequestBulkDelete,
        handleDeleteObject,
      }),
    );

    const input = document.createElement('input');
    result.current.onKeyDown({
      target: input,
      ctrlKey: true,
      metaKey: false,
      key: 'a',
      preventDefault: vi.fn(),
    } as unknown as KeyboardEvent<HTMLDivElement>);
    result.current.onKeyDown({
      target: input,
      ctrlKey: false,
      metaKey: false,
      key: 'Delete',
      preventDefault: vi.fn(),
    } as unknown as KeyboardEvent<HTMLDivElement>);

    expect(bulkSelect.selectAll).not.toHaveBeenCalled();
    expect(onRequestBulkDelete).not.toHaveBeenCalled();
    expect(handleDeleteObject).not.toHaveBeenCalled();
  });

  it('requests confirmation instead of immediately deleting on bulk Delete key', () => {
    const bulkSelect = makeBulkSelect(true);
    const onRequestBulkDelete = vi.fn();
    const { result } = renderHook(() =>
      useObjectListKeyboard({
        activePane: 'objectList',
        mutationsDisabled: false,
        selectedObjectFolderPath: 'Amber',
        objects,
        bulkSelect,
        setActivePane: vi.fn(),
        onRequestBulkDelete,
        handleDeleteObject: vi.fn(),
      }),
    );

    const preventDefault = vi.fn();
    result.current.onKeyDown({
      target: document.createElement('div'),
      ctrlKey: false,
      metaKey: false,
      key: 'Delete',
      preventDefault,
    } as unknown as KeyboardEvent<HTMLDivElement>);

    expect(preventDefault).toHaveBeenCalled();
    expect(onRequestBulkDelete).toHaveBeenCalledTimes(1);
  });
});
