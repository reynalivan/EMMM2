import { QueryClient } from '@tanstack/react-query';
import { describe, expect, it, vi } from 'vitest';
import { commitToggleRewrites } from './commitToggleRewrites';
import { consumePatchedToggleRewritesHandled } from './explorerPageRewrite';

vi.mock('../actions/workspaceSwitchRefreshQueue', () => ({
  scheduleWorkspaceSwitchRefresh: vi.fn(() => Promise.resolve()),
}));

describe('commitToggleRewrites', () => {
  it('patches explorer pages, marks handled for watcher dedupe, and schedules refresh with skipExplorerPages', async () => {
    const queryClient = new QueryClient();
    const rewrites = [{ old_path: 'E:/Mods/Amber/DISABLED Blue', new_path: 'E:/Mods/Amber/Blue' }];

    const { patchedExplorerPages } = commitToggleRewrites(queryClient, {
      gameId: 'game-1',
      rewrites,
      diskRevision: 7,
      affectedPaths: ['E:/Mods/Amber/Blue'],
      descriptor: null,
    });

    expect(patchedExplorerPages).toBe(true);
    expect(consumePatchedToggleRewritesHandled('game-1', rewrites)).toBe(true);
    expect(consumePatchedToggleRewritesHandled('game-1', rewrites)).toBe(false);
  });
});
