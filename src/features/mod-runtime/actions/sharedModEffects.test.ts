import { QueryClient } from '@tanstack/react-query';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { useAppStore } from '@/app/store';
import { runSharedModActiveContextToggle } from './sharedModEffects';

const toggleModSafeMock = vi.fn();
const applyRuntimePathInvalidationMutationResultMock = vi.fn();
const toastSuccessMock = vi.fn();

vi.mock('../../../shared/api/tauri/bindings', () => ({
  sparse: (value: unknown) => value,
  commands: {
    toggleModSafe: (...args: unknown[]) => toggleModSafeMock(...args),
  },
}));

vi.mock('@/features/workspace-runtime/@x/mod-runtime', () => ({
  applyRuntimePathInvalidationMutationResult: (...args: unknown[]) =>
    applyRuntimePathInvalidationMutationResultMock(...args),
}));

vi.mock('@/shared/ui/toast', () => ({
  toast: {
    success: (...args: unknown[]) => toastSuccessMock(...args),
  },
}));

describe('runSharedModActiveContextToggle', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    toggleModSafeMock.mockResolvedValue(undefined);
    applyRuntimePathInvalidationMutationResultMock.mockResolvedValue(undefined);
    useAppStore.setState({
      activeGameId: 'game-1',
      gridSelection: new Set(['E:/Mods/ALBEDO/Private Outfit']),
      selectedModPath: 'E:/Mods/ALBEDO/Private Outfit',
    });
  });

  it('invalidates the rewritten path after safety reclassification', async () => {
    const queryClient = new QueryClient();
    const setNodeEnabled = vi.fn().mockResolvedValue('E:/Mods/DISABLED Private Outfit');

    await runSharedModActiveContextToggle({
      activeGameId: 'game-1',
      folder: {
        path: 'E:/Mods/ALBEDO/Private Outfit',
        name: 'Private Outfit',
        folder_name: 'Private Outfit',
        is_safe: false,
        is_safety_classified: true,
        contains_safe_mods: false,
        contains_unsafe_mods: true,
        is_enabled: true,
        node_type: 'FlatModRoot',
        classification_reasons: [],
        id: null,
        owner_object_id: null,
        owner_object_folder_path: null,
        is_directory: true,
        thumbnail_path: null,
        modified_at: 0,
        size_bytes: 0,
        has_info_json: false,
        is_favorite: false,
        is_misplaced: false,
        metadata: null,
        category: null,
        conflict_group_id: null,
        conflict_state: null,
        warnings: [],
      },
      queryClient,
      switchSurface: 'preview',
      switchActions: { setNodeEnabled },
      translate: (key: string) => key,
    });

    expect(toggleModSafeMock).toHaveBeenCalledWith(
      'game-1',
      'E:/Mods/DISABLED Private Outfit',
      true,
    );
    expect(applyRuntimePathInvalidationMutationResultMock).toHaveBeenCalledWith(
      queryClient,
      ['E:/Mods/DISABLED Private Outfit'],
      'workspaceStructure',
    );
  });

  it('aborts safely before toggleModSafe if activeGameId changes mid-flight', async () => {
    const queryClient = new QueryClient();
    const setNodeEnabled = vi.fn().mockImplementation(async () => {
      useAppStore.setState({ activeGameId: 'game-2' });
      return 'E:/Mods/DISABLED Private Outfit';
    });

    await runSharedModActiveContextToggle({
      activeGameId: 'game-1',
      folder: {
        path: 'E:/Mods/ALBEDO/Private Outfit',
        name: 'Private Outfit',
        folder_name: 'Private Outfit',
        is_safe: false,
        is_safety_classified: true,
        contains_safe_mods: false,
        contains_unsafe_mods: true,
        is_enabled: true,
        node_type: 'FlatModRoot',
        classification_reasons: [],
        id: null,
        owner_object_id: null,
        owner_object_folder_path: null,
        is_directory: true,
        thumbnail_path: null,
        modified_at: 0,
        size_bytes: 0,
        has_info_json: false,
        is_favorite: false,
        is_misplaced: false,
        metadata: null,
        category: null,
        conflict_group_id: null,
        conflict_state: null,
        warnings: [],
      },
      queryClient,
      switchSurface: 'preview',
      switchActions: { setNodeEnabled },
      translate: (key: string) => key,
    });

    expect(toggleModSafeMock).not.toHaveBeenCalled();
    expect(applyRuntimePathInvalidationMutationResultMock).not.toHaveBeenCalled();
  });

  it.each([null, undefined])(
    'exits early without toggling safety or showing success when setNodeEnabled returns %s',
    async (outcome) => {
      const queryClient = new QueryClient();
      const setNodeEnabled = vi.fn().mockResolvedValue(outcome);

      await runSharedModActiveContextToggle({
        activeGameId: 'game-1',
        folder: {
          path: 'E:/Mods/ALBEDO/Private Outfit',
          name: 'Private Outfit',
          folder_name: 'Private Outfit',
          is_safe: false,
          is_safety_classified: true,
          contains_safe_mods: false,
          contains_unsafe_mods: true,
          is_enabled: true,
          node_type: 'FlatModRoot',
          classification_reasons: [],
          id: null,
          owner_object_id: null,
          owner_object_folder_path: null,
          is_directory: true,
          thumbnail_path: null,
          modified_at: 0,
          size_bytes: 0,
          has_info_json: false,
          is_favorite: false,
          is_misplaced: false,
          metadata: null,
          category: null,
          conflict_group_id: null,
          conflict_state: null,
          warnings: [],
        },
        queryClient,
        switchSurface: 'preview',
        switchActions: { setNodeEnabled },
        translate: (key: string) => key,
      });

      expect(toggleModSafeMock).not.toHaveBeenCalled();
      expect(toastSuccessMock).not.toHaveBeenCalled();
      expect(applyRuntimePathInvalidationMutationResultMock).not.toHaveBeenCalled();
      expect(useAppStore.getState().gridSelection.has('E:/Mods/ALBEDO/Private Outfit')).toBe(true);
    },
  );
});
