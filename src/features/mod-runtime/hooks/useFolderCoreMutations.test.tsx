import { act, renderHook } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { createWrapper } from '../../../tests/testing/test-utils';
import { useDeleteMod, useRenameMod } from './useFolderCoreMutations';

vi.unmock('@tanstack/react-query');

const coreMocks = vi.hoisted(() => ({
  renameModFolder: vi.fn(),
  deleteMod: vi.fn(),
  openFileInUseRetryDialog: vi.fn().mockReturnValue(false),
  reconcileDiskStateCmd: vi.fn(),
  toastError: vi.fn(),
}));

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    renameModFolder: (...args: unknown[]) => coreMocks.renameModFolder(...args),
    deleteMod: (...args: unknown[]) => coreMocks.deleteMod(...args),
    reconcileDiskStateCmd: (...args: unknown[]) => coreMocks.reconcileDiskStateCmd(...args),
    getSettings: vi.fn().mockResolvedValue({ games: [] }),
  },
}));

vi.mock('@/features/workspace-runtime/@x/mod-runtime', async (importOriginal) => {
  const actual =
    await importOriginal<typeof import('@/features/workspace-runtime/@x/mod-runtime')>();
  return {
    ...actual,
    openFileInUseRetryDialog: (...args: unknown[]) => coreMocks.openFileInUseRetryDialog(...args),
  };
});

vi.mock('@/shared/ui/toast', () => ({
  toast: {
    info: vi.fn(),
    success: vi.fn(),
    error: (...args: unknown[]) => coreMocks.toastError(...args),
  },
}));

describe('useFolderCoreMutations', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    coreMocks.openFileInUseRetryDialog.mockReturnValue(false);
  });

  it('delegates FILE_IN_USE errors to openFileInUseRetryDialog during rename', async () => {
    coreMocks.renameModFolder.mockRejectedValueOnce({
      kind: 'FileInUse',
      details: { target_path: 'C:/Mods/ModA', processes: [] },
    });
    coreMocks.openFileInUseRetryDialog.mockReturnValueOnce(true);

    const { result } = renderHook(() => useRenameMod(), { wrapper: createWrapper });

    await act(async () => {
      await expect(
        result.current.mutateAsync({
          folderPath: 'C:/Mods/ModA',
          newName: 'ModB',
          gameId: 'game-1',
        }),
      ).rejects.toBeDefined();
    });

    expect(coreMocks.openFileInUseRetryDialog).toHaveBeenCalled();
    expect(coreMocks.toastError).not.toHaveBeenCalled();
  });

  it('triggers disk repair recovery when folder is missing on disk during delete', async () => {
    coreMocks.deleteMod.mockRejectedValueOnce(new Error('Folder not found on disk'));
    coreMocks.reconcileDiskStateCmd.mockResolvedValueOnce({ changed: false });

    const { result } = renderHook(() => useDeleteMod(), { wrapper: createWrapper });

    await act(async () => {
      await expect(
        result.current.mutateAsync({
          path: 'C:/Mods/Missing',
          gameId: 'game-1',
        }),
      ).rejects.toBeDefined();
    });

    expect(coreMocks.reconcileDiskStateCmd).toHaveBeenCalledWith(
      'game-1',
      'ManualRepair',
      null,
      true,
    );
  });
});
