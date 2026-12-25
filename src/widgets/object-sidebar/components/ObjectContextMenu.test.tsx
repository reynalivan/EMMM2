import { render, screen, fireEvent } from '@testing-library/react';
import { describe, it, expect, vi } from 'vitest';
import { ObjectContextMenu, type ContextMenuTarget } from './ObjectContextMenu';
import type { WorkspaceCapabilities } from '@/entities/workspace';

// Mock inner components to simplify
vi.mock('../../../shared/ui/components/ui/ContextMenu', () => ({
  ContextMenuItem: ({
    children,
    onClick,
    disabled,
  }: {
    children: React.ReactNode;
    onClick?: () => void;
    disabled?: boolean;
  }) => (
    <button onClick={onClick} disabled={disabled}>
      {children}
    </button>
  ),
  ContextMenuSeparator: () => <hr />,
  ContextMenuSub: ({ children, label }: { children: React.ReactNode; label: React.ReactNode }) => (
    <div>
      {label}
      <div>{children}</div>
    </div>
  ),
}));

describe('ObjectContextMenu', () => {
  const dummyCategories = [{ name: 'Character', label: 'Characters' }];
  const baseCapabilities: WorkspaceCapabilities = {
    can_toggle: true,
    can_rename: true,
    can_delete: true,
    can_move: false,
    can_toggle_safe: false,
    can_sync: true,
    can_enable_only_this: false,
    can_pin: true,
    can_edit_metadata: true,
    can_reveal_in_explorer: true,
    can_move_category: true,
    can_open_in_explorer: true,
  };
  const createHandlers = () => ({
    onEditObject: vi.fn(),
    onSyncWithDb: vi.fn(),
    onDeleteObject: vi.fn(),
    onPin: vi.fn(),
    onMoveCategory: vi.fn(),
    onRevealInExplorer: vi.fn(),
    onEnableObject: vi.fn(),
    onDisableObject: vi.fn(),
    onDisableObjectMods: vi.fn(),
  });

  it('renders unpinned object menu and wires actions', () => {
    const handlers = createHandlers();
    const itemTarget: ContextMenuTarget = {
      id: '1',
      name: 'Zeta',
      isEnabled: true,
      isPinned: false,
      capabilities: baseCapabilities,
    };

    render(
      <ObjectContextMenu
        item={itemTarget}
        isSyncing={false}
        categories={dummyCategories}
        {...handlers}
      />,
    );

    expect(screen.getByText('Edit Metadata')).toBeInTheDocument();
    expect(screen.getByText('Reveal in File Explorer')).toBeInTheDocument();
    expect(screen.getByText('Pin to Top')).toBeInTheDocument();
    expect(screen.getByText('Disable')).toBeInTheDocument();
    expect(screen.queryByText('Enable')).toBeNull();
    expect(screen.getByText('Move Category...')).toBeInTheDocument();
    expect(screen.getByText('Characters')).toBeInTheDocument();
    expect(screen.getByText('Sync with DB')).toBeInTheDocument();
    expect(screen.getByText('Delete Object')).toBeInTheDocument();

    fireEvent.click(screen.getByText('Edit Metadata'));
    fireEvent.click(screen.getByText('Reveal in File Explorer'));
    fireEvent.click(screen.getByText('Pin to Top'));
    fireEvent.click(screen.getByText('Disable'));
    fireEvent.click(screen.getByText('Characters'));
    fireEvent.click(screen.getByText('Sync with DB'));
    fireEvent.click(screen.getByText('Delete Object'));

    expect(handlers.onEditObject).toHaveBeenCalledWith('1');
    expect(handlers.onRevealInExplorer).toHaveBeenCalledWith('1');
    expect(handlers.onPin).toHaveBeenCalledWith('1');
    expect(handlers.onDisableObject).toHaveBeenCalledWith('1');
    expect(handlers.onMoveCategory).toHaveBeenCalledWith('1', 'Character', 'object');
    expect(handlers.onSyncWithDb).toHaveBeenCalledWith('1', 'Zeta');
    expect(handlers.onDeleteObject).toHaveBeenCalledWith('1');
  });

  it('renders pinned disabled object menu with enable action only', () => {
    const handlers = createHandlers();
    const itemTarget: ContextMenuTarget = {
      id: '2',
      name: 'Amber',
      isEnabled: false,
      isPinned: true,
      capabilities: baseCapabilities,
    };

    render(
      <ObjectContextMenu
        item={itemTarget}
        isSyncing={false}
        categories={dummyCategories}
        {...handlers}
      />,
    );

    expect(screen.getByText('Unpin Objects')).toBeInTheDocument();
    expect(screen.getByText('Enable')).toBeInTheDocument();
    expect(screen.queryByText('Disable')).toBeNull();

    fireEvent.click(screen.getByText('Enable'));
    expect(handlers.onEnableObject).toHaveBeenCalledWith('2');
  });

  it('disables sync action while syncing', () => {
    const handlers = createHandlers();
    const itemTarget: ContextMenuTarget = {
      id: '3',
      name: 'Kaeya',
      isEnabled: true,
      isPinned: false,
      capabilities: baseCapabilities,
    };

    render(
      <ObjectContextMenu item={itemTarget} isSyncing categories={dummyCategories} {...handlers} />,
    );

    const syncButton = screen.getByRole('button', { name: 'Syncing...' });
    expect(syncButton).toBeDisabled();
    fireEvent.click(syncButton);
    expect(handlers.onSyncWithDb).not.toHaveBeenCalled();
  });

  it('triggers disable all mods in folder action when enabled mods action is available', () => {
    const handlers = createHandlers();
    const itemTarget: ContextMenuTarget = {
      id: 'obj-1',
      name: 'Raiden',
      isEnabled: false,
      isPinned: false,
      capabilities: baseCapabilities,
    };

    render(
      <ObjectContextMenu
        item={itemTarget}
        isSyncing={false}
        categories={dummyCategories}
        {...handlers}
      />,
    );

    const disableAllButton = screen.getByRole('button', { name: 'Disable All Mods in Folder' });
    fireEvent.click(disableAllButton);
    expect(handlers.onDisableObjectMods).toHaveBeenCalledWith('obj-1');
  });
});
