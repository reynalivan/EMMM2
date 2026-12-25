import { render } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { WorkspaceContentFallback } from './WorkspaceContentFallback';

describe('WorkspaceContentFallback', () => {
  it('renders single-pane skeletons for individual Mods workspace slots without nesting 3 panes', () => {
    const sidebar = render(<WorkspaceContentFallback view="mods-sidebar" />);
    expect(sidebar.container.querySelectorAll('.border-r').length).toBe(1);
    expect(sidebar.container.querySelectorAll('.border-l').length).toBe(0);

    const grid = render(<WorkspaceContentFallback view="mods-grid" />);
    expect(grid.container.querySelectorAll('.border-r').length).toBe(0);
    expect(grid.container.querySelectorAll('.border-l').length).toBe(0);

    const preview = render(<WorkspaceContentFallback view="mods-preview" />);
    expect(preview.container.querySelectorAll('.border-l').length).toBe(1);
    expect(preview.container.querySelectorAll('.border-r').length).toBe(0);
  });

  it('does not add duplicate topbar padding for AppShell-inset views (history, discover, browser)', () => {
    for (const view of ['history', 'discover', 'browser'] as const) {
      const { container } = render(<WorkspaceContentFallback view={view} />);
      const root = container.firstElementChild;
      expect(root?.className).not.toContain('workspace-topbar-height');
    }
  });
});
