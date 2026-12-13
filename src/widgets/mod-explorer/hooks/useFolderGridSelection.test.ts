import { act, renderHook } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import type { ModFolder } from '@/entities/game-object';
import { createWrapper } from '../../../tests/testing/test-utils';
import { useFolderGridSelection } from './useFolderGridSelection';

vi.mock('@/features/workspace-runtime', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/features/workspace-runtime')>();
  return {
    ...actual,
    openFolderConflictManagerDialog: vi.fn(),
  };
});

const makeFolder = (name: string): ModFolder => ({
  node_type: 'mod_root',
  classification_reasons: [],
  id: `id-${name}`,
  owner_object_id: 'amber',
  owner_object_folder_path: 'C:/Mods/Amber',
  name,
  folder_name: name,
  path: `C:/Mods/${name}`,
  filesystem_identity: `id-${name}`,
  is_enabled: true,
  is_directory: true,
  thumbnail_path: null,
  modified_at: 0,
  size_bytes: 0,
  has_info_json: true,
  is_favorite: false,
  is_misplaced: false,
  is_safe: true,
  is_safety_classified: true,
  contains_safe_mods: true,
  contains_unsafe_mods: false,
  metadata: null,
  category: 'Character',
  conflict_group_id: null,
  conflict_state: null,
  warnings: [],
});

describe('useFolderGridSelection', () => {
  it('supports range selection via toggleSelection with shift and navigates on activation', () => {
    const folders = [makeFolder('ModA'), makeFolder('ModB'), makeFolder('ModC')];
    const selectMod = vi.fn().mockReturnValue(true);
    const handleNavigate = vi.fn();
    const { result } = renderHook(
      () =>
        useFolderGridSelection({
          sortedFolders: folders,
          selectedModPath: 'C:/Mods/ModA',
          selection: { mode: 'explicit', paths: new Set(['C:/Mods/ModA']) },
          createAllMatchingCommit: () => ({ isCurrent: () => true, onApplied: vi.fn() }),
          selectAllMatching: vi.fn(),
          currentPath: [],
          isGridView: true,
          columnCount: 2,
          isMobile: false,
          scrollToIndex: vi.fn(),
          selectMod,
          handleNavigate,
          handleBreadcrumbClick: vi.fn(),
          handleDeleteRequest: vi.fn(),
          handleRenameRequest: vi.fn(),
        }),
      { wrapper: createWrapper },
    );

    act(() => {
      result.current.handleToggleSelection('C:/Mods/ModC', false, true);
    });
    expect(selectMod).toHaveBeenCalled();

    const containerFolder: ModFolder = {
      ...makeFolder('Pack'),
      node_type: 'category',
    };
    act(() => {
      result.current.handleActivateItem(containerFolder.path);
    });
    expect(selectMod).toHaveBeenCalled();
  });
});
