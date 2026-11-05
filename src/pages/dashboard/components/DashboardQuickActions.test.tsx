import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { DashboardQuickActions } from './DashboardQuickActions';

describe('DashboardQuickActions', () => {
  it('opens Mod Inbox from its primary dashboard card', () => {
    const setWorkspaceView = vi.fn();
    render(<DashboardQuickActions setWorkspaceView={setWorkspaceView} />);

    fireEvent.click(screen.getByRole('button', { name: /Mod Inbox/ }));

    expect(setWorkspaceView).toHaveBeenCalledWith('mod-inbox');
  });

  it('keeps mod management separate from discovery and downloads', () => {
    render(<DashboardQuickActions setWorkspaceView={vi.fn()} />);

    expect(screen.getAllByRole('button')).toHaveLength(4);
    expect(screen.getByRole('button', { name: /Mods Manager/ })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /Mod Inbox/ })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /Discover/ })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /Downloads/ })).toBeInTheDocument();
  });
});
