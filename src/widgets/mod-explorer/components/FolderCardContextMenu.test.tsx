import { render } from '@testing-library/react';
import type { ReactNode } from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { WorkspaceExplorerNode } from '@/entities/workspace';
import FolderCardContextMenu from './FolderCardContextMenu';

const menuMocks = vi.hoisted(() => ({
  useModContextMenuItems: vi.fn((opts: Record<string, unknown>) => {
    menuMocks.lastItemsArg = opts;
    return [];
  }),
  lastItemsArg: null as Record<string, unknown> | null,
}));

vi.mock('../../../shared/ui/components/ui/ContextMenu', () => ({
  ContextMenuItem: ({ children }: { children: ReactNode }) => <div>{children}</div>,
  ContextMenuSeparator: () => <hr />,
}));

vi.mock('@/features/mod-runtime', () => ({
  useModContextMenuActions: () => ({
    openExplorer: vi.fn(),
    pasteThumbnailFromClipboard: vi.fn(),
    importThumbnail: vi.fn(),
  }),
  useModContextMenuItems: (opts: Record<string, unknown>) => menuMocks.useModContextMenuItems(opts),
}));

const folderNode: WorkspaceExplorerNode = {
  node_type: 'mod_root',
  classification_reasons: [],
  id: 'mod-a',
  owner_object_id: 'amber',
  owner_object_folder_path: 'C:/Mods/Amber',
  name: 'ModA',
  folder_name: 'ModA',
  path: 'C:/Mods/Amber/ModA',
  filesystem_identity: 'id-1',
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
  node_kind: 'terminal_mod',
  display_mode: 'flat_mod',
  type_chip: null,
  display_name: 'ModA',
  is_effectively_active: true,
  ancestor_disabled: false,
  inactive_reason: null,
  warning_state: 'none',
  primary_warning: null,
  switch_state: 'enabled',
  switch_reason: null,
  switch_policy_key: 'mod',
  capabilities: {
    can_toggle: true,
    can_rename: true,
    can_delete: true,
    can_move: true,
    can_toggle_safe: true,
    can_sync: true,
    can_enable_only_this: true,
    can_pin: true,
    can_edit_metadata: true,
    can_reveal_in_explorer: true,
    can_move_category: true,
    can_open_in_explorer: true,
  },
  can_navigate: true,
};

describe('FolderCardContextMenu', () => {
  beforeEach(() => {
    menuMocks.lastItemsArg = null;
  });

  it('omits paste and import thumbnail handlers when mutationsDisabled is true', () => {
    render(
      <FolderCardContextMenu
        folder={folderNode}
        onRename={vi.fn()}
        onDelete={vi.fn()}
        onToggle={vi.fn()}
        onToggleFavorite={vi.fn()}
        mutationsDisabled={true}
      />,
    );

    expect(menuMocks.lastItemsArg?.onPasteThumbnail).toBeUndefined();
    expect(menuMocks.lastItemsArg?.onImportThumbnail).toBeUndefined();
  });

  it('wires paste and import thumbnail handlers when mutationsDisabled is false', () => {
    render(
      <FolderCardContextMenu
        folder={folderNode}
        onRename={vi.fn()}
        onDelete={vi.fn()}
        onToggle={vi.fn()}
        onToggleFavorite={vi.fn()}
        mutationsDisabled={false}
      />,
    );

    expect(typeof menuMocks.lastItemsArg?.onPasteThumbnail).toBe('function');
    expect(typeof menuMocks.lastItemsArg?.onImportThumbnail).toBe('function');
  });

  it('passes onInspectConflicts through to context menu items', () => {
    const onInspectConflicts = vi.fn();
    render(
      <FolderCardContextMenu
        folder={folderNode}
        onRename={vi.fn()}
        onDelete={vi.fn()}
        onToggle={vi.fn()}
        onToggleFavorite={vi.fn()}
        onInspectConflicts={onInspectConflicts}
      />,
    );

    expect(menuMocks.lastItemsArg?.onInspectConflicts).toBe(onInspectConflicts);
  });
});
