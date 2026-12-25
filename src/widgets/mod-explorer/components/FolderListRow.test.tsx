import React from 'react';
import { render, screen, fireEvent } from '@/tests/testing/test-utils';
import { describe, it, expect, vi } from 'vitest';
import FolderListRow from './FolderListRow';
import type { WorkspaceCapabilities, WorkspaceExplorerNode } from '@/entities/workspace';

vi.mock('@/entities/mod', () => ({
  useThumbnail: vi.fn((_gameId: string, _path: string) => ({ data: null, isLoading: false })),
}));
vi.mock('@/features/mod-runtime', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/features/mod-runtime')>()),
  useModContextMenuItems: () => [],
}));
vi.mock('../../mod-runtime/actions/useModContextMenuActions', () => ({
  useModContextMenuActions: () => ({
    openExplorer: vi.fn(),
    pasteThumbnailFromClipboard: vi.fn(),
    importThumbnail: vi.fn(),
  }),
}));
vi.mock('@tauri-apps/api/core', () => ({
  convertFileSrc: vi.fn(),
}));

// ContextMenu is wrapped
vi.mock('../../../shared/ui/components/ui/ContextMenu', () => ({
  ContextMenu: ({ children, content }: { children: React.ReactNode; content: React.ReactNode }) => (
    <div data-testid="context-menu-wrapper">
      {children}
      <div data-testid="context-menu-content" className="hidden">
        {content}
      </div>
    </div>
  ),
  ContextMenuItem: ({ children, onClick }: { children: React.ReactNode; onClick: () => void }) => (
    <button onClick={onClick}>{children}</button>
  ),
  ContextMenuSeparator: () => <hr />,
}));

describe('FolderListRow', () => {
  const baseCapabilities: WorkspaceCapabilities = {
    can_toggle: true,
    can_rename: true,
    can_delete: true,
    can_move: true,
    can_toggle_safe: true,
    can_sync: true,
    can_enable_only_this: false,
    can_pin: true,
    can_edit_metadata: false,
    can_reveal_in_explorer: true,
    can_move_category: false,
    can_open_in_explorer: true,
  };

  const dummyFolder: WorkspaceExplorerNode = {
    id: null,
    owner_object_id: null,
    owner_object_folder_path: null,
    conflict_group_id: null,
    conflict_state: null,
    path: 'C:\\mods\\folder1',
    name: 'Folder 1',
    folder_name: 'Folder 1',
    is_enabled: true,
    is_favorite: false,
    is_safe: true,
    is_safety_classified: true,
    contains_safe_mods: true,
    contains_unsafe_mods: false,
    node_type: 'ModPackRoot',
    is_directory: true,
    classification_reasons: [],
    thumbnail_path: null,
    modified_at: 0,
    size_bytes: 0,
    has_info_json: false,
    is_misplaced: false,
    metadata: null,
    category: null,
    warnings: [],
    node_kind: 'terminal_mod',
    display_mode: 'mod_pack',
    type_chip: 'mod_pack',
    display_name: 'Folder 1',
    is_effectively_active: true,
    ancestor_disabled: false,
    inactive_reason: null,
    warning_state: 'none',
    primary_warning: null,
    switch_state: 'enabled',
    switch_reason: null,
    switch_policy_key: 'mod',
    capabilities: baseCapabilities,
    can_navigate: false,
  };

  it('renders folder info correctly', () => {
    const toggleSelection = vi.fn();

    render(
      <FolderListRow item={dummyFolder} isSelected={false} toggleSelection={toggleSelection} />,
    );

    expect(screen.getByText('Folder 1')).toBeInTheDocument();
  });

  it('centers the selection checkbox over the thumbnail in compact rows', () => {
    render(<FolderListRow item={dummyFolder} isSelected toggleSelection={vi.fn()} />);

    const selectionCheckbox = screen.getAllByRole('checkbox', { hidden: true })[0];
    expect(selectionCheckbox.parentElement).toHaveClass('inset-0');
    expect(selectionCheckbox.parentElement).toHaveClass('items-center');
    expect(selectionCheckbox.parentElement).toHaveClass('justify-center');
  });

  it('shows an optimistic switch state while keeping the pending row switch interactive', () => {
    const disabledFolder = {
      ...dummyFolder,
      is_enabled: false,
      is_effectively_active: false,
      switch_state: 'disabled' as const,
    };
    const onToggleEnabled = vi.fn();

    render(
      <FolderListRow
        item={disabledFolder}
        isSelected={false}
        toggleSelection={vi.fn()}
        onToggleEnabled={onToggleEnabled}
        pendingDesiredEnabled
        isSwitchBusy
      />,
    );

    const switchControl = screen.getAllByRole('checkbox', { hidden: true })[1];
    expect(switchControl).toBeChecked();
    expect(switchControl).toBeEnabled();
    expect(switchControl).toHaveAttribute('aria-busy', 'true');
    expect(screen.getByText('Enabled')).toBeInTheDocument();
    expect(screen.queryByRole('status')).not.toBeInTheDocument();

    fireEvent.click(switchControl);
    expect(onToggleEnabled).toHaveBeenCalledWith(disabledFolder);
  });

  it('calls selection correctly on click', () => {
    const toggleSelection = vi.fn();
    const onActivate = vi.fn();

    render(
      <FolderListRow
        item={dummyFolder}
        isSelected={false}
        toggleSelection={toggleSelection}
        onActivate={onActivate}
      />,
    );

    fireEvent.click(screen.getByText('Folder 1'));
    expect(onActivate).toHaveBeenCalledWith('C:\\mods\\folder1');
    expect(toggleSelection).not.toHaveBeenCalled();
  });

  it('does not select InternalAssets on click', () => {
    const toggleSelection = vi.fn();
    const onActivate = vi.fn();

    render(
      <FolderListRow
        item={{
          ...dummyFolder,
          node_type: 'InternalAssets',
          display_mode: 'internal_assets',
          can_navigate: false,
        }}
        isSelected={false}
        toggleSelection={toggleSelection}
        onActivate={onActivate}
      />,
    );

    fireEvent.click(screen.getByText('Folder 1'));
    expect(onActivate).not.toHaveBeenCalled();
    expect(toggleSelection).not.toHaveBeenCalled();
  });

  it('navigates on double-click only when navigable and hides type chip when locked by parent', () => {
    const onNavigate = vi.fn();
    const navigableContainer = {
      ...dummyFolder,
      name: 'Characters',
      display_name: 'Characters',
      folder_name: 'DISABLED Characters',
      node_type: 'ContainerFolder' as const,
      node_kind: 'container' as const,
      display_mode: 'container_folder' as const,
      type_chip: null,
      can_navigate: true,
    };

    const { rerender } = render(
      <FolderListRow
        item={navigableContainer}
        isSelected={false}
        toggleSelection={vi.fn()}
        onNavigate={onNavigate}
      />,
    );

    fireEvent.doubleClick(screen.getByText('Characters'));
    expect(onNavigate).toHaveBeenCalledWith('DISABLED Characters');

    onNavigate.mockClear();
    rerender(
      <FolderListRow
        item={{
          ...dummyFolder,
          node_type: 'InternalAssets',
          display_mode: 'internal_assets',
          type_chip: 'mod_pack',
          can_navigate: true,
        }}
        isSelected={false}
        toggleSelection={vi.fn()}
        onNavigate={onNavigate}
        isLockedByParent
      />,
    );

    fireEvent.doubleClick(screen.getByText('Folder 1'));
    expect(onNavigate).not.toHaveBeenCalled();
    expect(screen.queryByText('Mod Pack')).not.toBeInTheDocument();
  });
});
