import { render, screen, fireEvent, createEvent } from '../../../tests/testing/test-utils';
import FolderCard from './FolderCard';
import { beforeEach, vi, describe, it, expect } from 'vitest';
import type { WorkspaceCapabilities, WorkspaceExplorerNode } from '@/entities/workspace';

// Mock dependencies
vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(),
  convertFileSrc: vi.fn((path) => `asset://${path}`),
}));

vi.mock('@tauri-apps/plugin-dialog', () => ({
  open: vi.fn(),
  ask: vi.fn(),
  message: vi.fn(),
}));

// Mock ContextMenu to just render children
vi.mock('../../../shared/ui/components/ui/ContextMenu', () => ({
  ContextMenu: ({ children }: { children: React.ReactNode }) => <div>{children}</div>,
  ContextMenuItem: () => null,
  ContextMenuSeparator: () => null,
}));

vi.mock('./FolderCardContextMenu', () => ({
  default: () => null,
}));

vi.mock('./BulkContextMenu', () => ({
  default: () => null,
}));

const baseCapabilities: WorkspaceCapabilities = {
  can_toggle: true,
  can_rename: true,
  can_delete: true,
  can_move: false,
  can_toggle_safe: false,
  can_sync: false,
  can_enable_only_this: false,
  can_pin: false,
  can_edit_metadata: false,
  can_reveal_in_explorer: true,
  can_move_category: false,
  can_open_in_explorer: true,
};

const mockFolder: WorkspaceExplorerNode = {
  node_type: 'ContainerFolder',
  classification_reasons: [],
  id: null,
  owner_object_id: null,
  owner_object_folder_path: null,
  conflict_group_id: null,
  conflict_state: null,
  name: 'Test Mod',
  folder_name: 'Test Mod',
  path: '/mods/Test Mod',
  is_enabled: true,
  is_directory: true,
  thumbnail_path: null,
  modified_at: 1234567890,
  size_bytes: 1024,
  has_info_json: true,
  is_favorite: false,
  is_misplaced: false,
  is_safe: true,
  is_safety_classified: true,
  contains_safe_mods: true,
  contains_unsafe_mods: false,
  metadata: null,
  category: null,
  warnings: [],
  node_kind: 'container',
  display_mode: 'container_folder',
  type_chip: null,
  display_name: 'Test Mod',
  is_effectively_active: true,
  ancestor_disabled: false,
  inactive_reason: null,
  warning_state: 'none',
  primary_warning: null,
  switch_state: 'enabled',
  switch_reason: null,
  switch_policy_key: 'mod',
  capabilities: baseCapabilities,
  can_navigate: true,
};

describe('FolderCard', () => {
  beforeEach(() => vi.clearAllMocks());

  it('renders mod name', () => {
    render(
      <FolderCard
        folder={mockFolder}
        isSelected={false}
        onNavigate={vi.fn()}
        toggleSelection={vi.fn()}
      />,
    );
    expect(screen.getByText('Test Mod')).toBeInTheDocument();
  });

  it('shows the folder type beside the switch on hover instead of over the thumbnail', () => {
    const modPack = { ...mockFolder, type_chip: 'mod_pack' } as WorkspaceExplorerNode;
    render(
      <FolderCard
        folder={modPack}
        isSelected={false}
        onNavigate={vi.fn()}
        toggleSelection={vi.fn()}
      />,
    );

    const typeIcon = screen.getByRole('img', { name: 'Mod Pack' });
    expect(typeIcon).toHaveClass('tooltip', 'z-50');
    expect(typeIcon).toHaveAttribute('data-tip', 'Mod Pack');
    expect(document.querySelector('.aspect-\\[4\\/5\\]')?.contains(typeIcon)).toBe(false);
  });

  it('distinguishes active and selected cards', () => {
    const { rerender } = render(
      <FolderCard
        folder={mockFolder}
        isSelected
        isActive={false}
        onNavigate={vi.fn()}
        toggleSelection={vi.fn()}
      />,
    );

    const card = screen.getByRole('gridcell');
    expect(card).toHaveClass('border-primary/65');
    expect(card).toHaveClass('rounded-none');
    expect(card).toHaveClass('before:h-0.5', 'before:bg-primary');
    expect(card).not.toHaveClass('after:h-px');

    rerender(
      <FolderCard
        folder={mockFolder}
        isSelected={false}
        isActive
        onNavigate={vi.fn()}
        toggleSelection={vi.fn()}
      />,
    );

    expect(card).not.toHaveClass('border-primary/65');
    expect(card).toHaveClass('after:h-0.5');
    expect(screen.getByText('Test Mod')).toHaveClass('text-primary');
    expect(screen.getAllByRole('checkbox', { hidden: true })[0]?.parentElement).toHaveClass(
      'sm:opacity-0',
      'sm:group-hover:opacity-100',
    );
    expect(screen.getByTitle('Favorite')).toHaveClass('left-1.5', 'opacity-100');
  });

  it('handles click events', () => {
    const toggleSelection = vi.fn();
    const onActivate = vi.fn();

    render(
      <FolderCard
        folder={mockFolder}
        isSelected={false}
        onNavigate={vi.fn()}
        toggleSelection={toggleSelection}
        onActivate={onActivate}
      />,
    );

    fireEvent.click(screen.getByText('Test Mod'));
    expect(onActivate).toHaveBeenCalledWith(mockFolder.path);
    expect(toggleSelection).not.toHaveBeenCalled();
  });

  it('handles ctrl+click', () => {
    const toggleSelection = vi.fn();

    render(
      <FolderCard
        folder={mockFolder}
        isSelected={false}
        onNavigate={vi.fn()}
        toggleSelection={toggleSelection}
      />,
    );

    fireEvent.click(screen.getByText('Test Mod'), { ctrlKey: true });
    expect(toggleSelection).toHaveBeenCalledWith(mockFolder.path, true, false);
  });

  it('does not select InternalAssets on click', () => {
    const toggleSelection = vi.fn();
    const onActivate = vi.fn();
    const internalAssetFolder = {
      ...mockFolder,
      node_type: 'InternalAssets',
      display_mode: 'internal_assets',
      can_navigate: false,
    } as WorkspaceExplorerNode;

    render(
      <FolderCard
        folder={internalAssetFolder}
        isSelected={false}
        onNavigate={vi.fn()}
        toggleSelection={toggleSelection}
        onActivate={onActivate}
      />,
    );

    fireEvent.click(screen.getByText('Test Mod'));
    expect(onActivate).not.toHaveBeenCalled();
    expect(toggleSelection).not.toHaveBeenCalled();
  });

  it('handles double click', () => {
    const onNavigate = vi.fn();
    render(
      <FolderCard
        folder={mockFolder}
        isSelected={false}
        onNavigate={onNavigate}
        toggleSelection={vi.fn()}
      />,
    );

    const card = screen.getByRole('gridcell');
    expect(card).not.toHaveClass('overflow-hidden');
    expect(card).toHaveClass('hover:z-50');
    expect(screen.queryByRole('button', { name: /double-click to open/i })).not.toBeInTheDocument();
    expect(document.querySelector('[data-tip="Folder · Double-click to open"]')).toHaveClass(
      'z-50',
    );
    fireEvent.doubleClick(card);
    expect(onNavigate).toHaveBeenCalledWith(mockFolder.folder_name);
  });

  it('reflects enabled/disabled state visually (TC-13)', () => {
    const { rerender } = render(
      <FolderCard
        folder={mockFolder}
        isSelected={false}
        onNavigate={vi.fn()}
        toggleSelection={vi.fn()}
      />,
    );
    expect(screen.getByText('Enabled')).toBeInTheDocument();
    expect(screen.getAllByRole('checkbox', { hidden: true })[1]).toBeChecked();

    const disabledFolder = {
      ...mockFolder,
      is_enabled: false,
      switch_state: 'disabled' as const,
    };
    rerender(
      <FolderCard
        folder={disabledFolder}
        isSelected={false}
        onNavigate={vi.fn()}
        toggleSelection={vi.fn()}
      />,
    );
    expect(screen.getByText('Disabled')).toBeInTheDocument();
    expect(screen.getByText('Disabled')).toHaveClass('text-white/45');
    expect(screen.getAllByRole('checkbox', { hidden: true })[1]).not.toBeChecked();
  });

  it('keeps selection available when the card receives keyboard focus', () => {
    render(
      <FolderCard
        folder={mockFolder}
        isSelected={false}
        onNavigate={vi.fn()}
        toggleSelection={vi.fn()}
      />,
    );

    const selectionCheckbox = screen.getAllByRole('checkbox', { hidden: true })[0];
    expect(selectionCheckbox.parentElement).toHaveClass('sm:group-focus-within:opacity-100');
  });

  it('disables switch mutations when source is unavailable', () => {
    const onToggleEnabled = vi.fn();

    render(
      <FolderCard
        folder={mockFolder}
        isSelected={false}
        onNavigate={vi.fn()}
        toggleSelection={vi.fn()}
        onToggleEnabled={onToggleEnabled}
        mutationsDisabled
      />,
    );

    const switchControl = screen.getAllByRole('checkbox', { hidden: true })[1];
    expect(switchControl).toBeDisabled();
    fireEvent.click(switchControl);
    expect(onToggleEnabled).not.toHaveBeenCalled();
  });

  it('keeps the switch clickable while unrelated bulk mutations are locked', () => {
    const onToggleEnabled = vi.fn();
    render(
      <FolderCard
        folder={mockFolder}
        isSelected={false}
        onNavigate={vi.fn()}
        toggleSelection={vi.fn()}
        onToggleEnabled={onToggleEnabled}
        mutationsDisabled
        switchDisabled={false}
      />,
    );

    const switchControl = screen.getAllByRole('checkbox', { hidden: true })[1];
    expect(switchControl).not.toBeDisabled();
    fireEvent.click(switchControl);
    expect(onToggleEnabled).toHaveBeenCalledWith(mockFolder);
  });

  it('shows the latest pending state without disabling or replacing the switch', () => {
    const onToggleEnabled = vi.fn();
    const disabledFolder = {
      ...mockFolder,
      is_enabled: false,
      is_effectively_active: false,
      switch_state: 'disabled' as const,
    };

    render(
      <FolderCard
        folder={disabledFolder}
        isSelected={false}
        onNavigate={vi.fn()}
        toggleSelection={vi.fn()}
        onToggleEnabled={onToggleEnabled}
        pendingDesiredEnabled
        isSwitchBusy
      />,
    );

    const switchControl = screen.getAllByRole('checkbox', { hidden: true })[1];
    expect(switchControl).toBeChecked();
    expect(switchControl).toBeEnabled();
    expect(screen.getByText('Enabled')).toBeInTheDocument();
    expect(screen.queryByRole('status')).not.toBeInTheDocument();

    fireEvent.click(switchControl);
    expect(onToggleEnabled).toHaveBeenCalledWith(disabledFolder);
  });

  it('keeps conflict state on the thumbnail without a card outline (TC-13)', () => {
    const conflictFolder = { ...mockFolder, conflict_state: 'both' } as WorkspaceExplorerNode;
    render(
      <FolderCard
        folder={conflictFolder}
        isSelected={false}
        onNavigate={vi.fn()}
        toggleSelection={vi.fn()}
        hasConflict={false}
      />,
    );

    const card = screen.getByRole('gridcell');
    expect(card).not.toHaveClass('border-warning/60');
    expect(card).not.toHaveClass('ring-1');
    expect(card).not.toHaveClass('ring-warning/40');
    expect(card).toHaveClass('after:bg-warning/90');
    expect(screen.getByRole('img', { name: 'Name Conflict' })).toBeInTheDocument();
  });

  it('shows name and hash conflict indicators together', () => {
    const conflictFolder = { ...mockFolder, conflict_state: 'both' } as WorkspaceExplorerNode;
    render(
      <FolderCard
        folder={conflictFolder}
        isSelected={false}
        onNavigate={vi.fn()}
        toggleSelection={vi.fn()}
        hasConflict
      />,
    );

    expect(screen.getByRole('img', { name: 'Name Conflict' })).toBeInTheDocument();
    expect(screen.getByRole('img', { name: 'Shared Hash' })).toBeInTheDocument();
  });

  it('allows conflict selection for the read-only info panel but blocks navigation and mutation', () => {
    const onActivate = vi.fn();
    const onNavigate = vi.fn();
    const onToggleEnabled = vi.fn();
    render(
      <FolderCard
        folder={mockFolder}
        isSelected={false}
        onNavigate={onNavigate}
        toggleSelection={vi.fn()}
        onActivate={onActivate}
        onToggleEnabled={onToggleEnabled}
        hasFolderNameConflict
        mutationsDisabled
      />,
    );

    const card = screen.getByRole('gridcell');
    fireEvent.click(card);
    fireEvent.doubleClick(card);
    fireEvent.click(screen.getAllByRole('checkbox', { hidden: true })[1]);

    expect(onActivate).toHaveBeenCalledWith(mockFolder.path);
    expect(onNavigate).not.toHaveBeenCalled();
    expect(onToggleEnabled).not.toHaveBeenCalled();
  });

  it('TC-21-01: renders Rename input and submits on Enter', () => {
    const onRenameSubmit = vi.fn();
    const onRenameCancel = vi.fn();

    render(
      <FolderCard
        folder={mockFolder}
        isSelected={false}
        onNavigate={vi.fn()}
        toggleSelection={vi.fn()}
        isRenaming={true}
        onRenameSubmit={onRenameSubmit}
        onRenameCancel={onRenameCancel}
      />,
    );

    const input = screen.getByDisplayValue('Test Mod');
    fireEvent.change(input, { target: { value: 'BetterName' } });
    fireEvent.keyDown(input, { key: 'Enter', code: 'Enter' });

    expect(onRenameSubmit).toHaveBeenCalledWith('BetterName');
    expect(onRenameCancel).not.toHaveBeenCalled();
  });

  it('opens a grouped conflict with the keyboard and exposes no candidate switch or selection', () => {
    const onActivate = vi.fn();
    render(
      <FolderCard
        folder={{
          ...mockFolder,
          conflict_group_id: 'conflict-1',
          is_enabled: false,
          is_effectively_active: false,
        }}
        isSelected={false}
        hasFolderNameConflict
        mutationsDisabled
        onNavigate={vi.fn()}
        toggleSelection={vi.fn()}
        onActivate={onActivate}
      />,
    );

    const card = screen.getByRole('gridcell', { name: 'Test Mod, folder name conflict' });
    expect(screen.getByText('Review conflict')).toBeInTheDocument();
    expect(screen.queryByRole('checkbox')).not.toBeInTheDocument();
    expect(card).not.toHaveClass('grayscale-[0.8]');
    fireEvent.keyDown(card, { key: 'Enter' });
    expect(onActivate).toHaveBeenCalledWith(mockFolder.path);
  });

  it('TC-21: cancels rename on Escape or Blur', () => {
    const onRenameSubmit = vi.fn();
    const onRenameCancel = vi.fn();

    render(
      <FolderCard
        folder={mockFolder}
        isSelected={false}
        onNavigate={vi.fn()}
        toggleSelection={vi.fn()}
        isRenaming={true}
        onRenameSubmit={onRenameSubmit}
        onRenameCancel={onRenameCancel}
      />,
    );

    const input = screen.getByDisplayValue('Test Mod');
    fireEvent.keyDown(input, { key: 'Escape', code: 'Escape' });
    expect(onRenameCancel).toHaveBeenCalledTimes(1);

    // Test onBlur
    fireEvent.blur(input);
    expect(onRenameCancel).toHaveBeenCalledTimes(2);
    expect(onRenameSubmit).not.toHaveBeenCalled();
  });

  it('renders compact status badges and touch-accessible favorite/checkbox controls', () => {
    const { rerender } = render(
      <FolderCard
        folder={mockFolder}
        isSelected={false}
        compact
        hasUpdate
        hasConflict
        isLockedByParent
        onNavigate={vi.fn()}
        toggleSelection={vi.fn()}
      />,
    );

    expect(screen.getByRole('img', { name: /shared hash/i })).toBeInTheDocument();
    expect(screen.queryByRole('img', { name: /update available/i })).not.toBeInTheDocument();
    expect(screen.getByTitle('Favorite')).toHaveClass('opacity-100', 'sm:opacity-0');
    expect(screen.getAllByRole('checkbox')[0]).toHaveClass('opacity-100', 'sm:opacity-0');

    rerender(
      <FolderCard
        folder={mockFolder}
        isSelected={false}
        compact
        hasUpdate
        onNavigate={vi.fn()}
        toggleSelection={vi.fn()}
      />,
    );
    expect(screen.getByRole('img', { name: /update available/i })).toBeInTheDocument();

    rerender(
      <FolderCard
        folder={{ ...mockFolder, warnings: ['Missing texture'] }}
        isSelected={false}
        compact
        onNavigate={vi.fn()}
        toggleSelection={vi.fn()}
      />,
    );
    expect(screen.getByRole('img', { name: /corrupt/i })).toBeInTheDocument();
  });

  it('preserves URL drop highlight on dragLeave into a child and clears it when leaving the card', () => {
    render(
      <FolderCard
        folder={mockFolder}
        isSelected={false}
        onNavigate={vi.fn()}
        toggleSelection={vi.fn()}
        onDropImageUrl={vi.fn()}
      />,
    );

    const card = screen.getByRole('gridcell');
    const title = screen.getByText('Test Mod');
    fireEvent.dragOver(card, {
      dataTransfer: { types: ['text/uri-list'], dropEffect: 'none' },
    });
    expect(card).toHaveAttribute('data-drop-target', 'true');

    const childLeave = createEvent.dragLeave(card);
    Object.defineProperty(childLeave, 'relatedTarget', { value: title });
    fireEvent(card, childLeave);
    expect(card).toHaveAttribute('data-drop-target', 'true');

    const outsideLeave = createEvent.dragLeave(card);
    Object.defineProperty(outsideLeave, 'relatedTarget', { value: document.body });
    fireEvent(card, outsideLeave);
    expect(card).not.toHaveAttribute('data-drop-target');
  });

  it('accepts only https dropped image URLs and ignores http/javascript URLs', () => {
    const onDropImageUrl = vi.fn();
    render(
      <FolderCard
        folder={mockFolder}
        isSelected={false}
        onNavigate={vi.fn()}
        toggleSelection={vi.fn()}
        onDropImageUrl={onDropImageUrl}
      />,
    );

    const card = screen.getByRole('gridcell');
    fireEvent.drop(card, {
      dataTransfer: {
        files: [],
        getData: (type: string) => (type === 'text/uri-list' ? 'http://example.com/a.png' : ''),
      },
    });
    fireEvent.drop(card, {
      dataTransfer: {
        files: [],
        getData: (type: string) => (type === 'text/uri-list' ? 'javascript:alert(1)' : ''),
      },
    });
    expect(onDropImageUrl).not.toHaveBeenCalled();

    fireEvent.drop(card, {
      dataTransfer: {
        files: [],
        getData: (type: string) =>
          type === 'text/uri-list' ? 'https://images.gamebanana.com/cover.png' : '',
      },
    });
    expect(onDropImageUrl).toHaveBeenCalledWith(
      mockFolder.path,
      mockFolder.name,
      'https://images.gamebanana.com/cover.png',
    );
  });
});
