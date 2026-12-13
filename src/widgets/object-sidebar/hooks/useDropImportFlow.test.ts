import { act, renderHook } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { useDropImportFlow } from './useDropImportFlow';

const dropMocks = vi.hoisted(() => ({
  openImportBatchWizard: vi.fn(),
  toastError: vi.fn(),
}));

vi.mock('@/entities/game', () => ({
  useActiveGame: () => ({ activeGame: { id: 'game-1', name: 'GIMI', mod_path: 'C:/Mods' } }),
}));

vi.mock('@/features/import-batches', () => ({
  openImportBatchWizard: (...args: unknown[]) => dropMocks.openImportBatchWizard(...args),
}));

vi.mock('@/shared/ui/toast', () => ({
  toast: {
    error: (...args: unknown[]) => dropMocks.toastError(...args),
  },
}));

describe('useDropImportFlow', () => {
  beforeEach(() => {
    dropMocks.openImportBatchWizard.mockReset();
    dropMocks.toastError.mockReset();
  });

  it('opens specific import wizard for newly created object even before objects list re-renders', async () => {
    const { result } = renderHook(() => useDropImportFlow({ objects: [] }));

    await act(async () => {
      await result.current.handleDropOnNewObjectSubmit('obj-new-1', 'Furina', [
        'C:/Downloads/mod.zip',
      ]);
    });

    expect(dropMocks.toastError).not.toHaveBeenCalled();
    expect(dropMocks.openImportBatchWizard).toHaveBeenCalledWith({
      kind: 'sources',
      gameId: 'game-1',
      flow: 'specific_import',
      targetMode: 'specific',
      targetObjectId: 'obj-new-1',
      targetSubpath: null,
      paths: ['C:/Downloads/mod.zip'],
    });
  });

  it('shows an error when dropping onto a missing existing object', async () => {
    const { result } = renderHook(() => useDropImportFlow({ objects: [] }));

    await act(async () => {
      await result.current.handleDropOnItem('missing-obj', ['C:/Downloads/mod.zip']);
    });

    expect(dropMocks.toastError).toHaveBeenCalledWith('Could not find target object.');
    expect(dropMocks.openImportBatchWizard).not.toHaveBeenCalled();
  });
});
