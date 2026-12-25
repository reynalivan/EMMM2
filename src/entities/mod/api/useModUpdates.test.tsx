import React from 'react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { listen } from '@tauri-apps/api/event';
import { act, renderHook } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { commands } from '@/shared/api/tauri/bindings';
import { useAutoModUpdateCheck, useModUpdates } from './useModUpdates';

vi.mock('@/shared/lib/appMode', () => ({ isDemoMode: false }));
vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    discoverCheckModUpdates: vi.fn(),
    discoverListModUpdates: vi.fn().mockResolvedValue([]),
  },
}));

function createWrapper() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return ({ children }: { children: React.ReactNode }) =>
    React.createElement(QueryClientProvider, { client }, children);
}

describe('useModUpdates', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    window.localStorage.clear();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it('persists last auto-check timestamp only after discoverCheckModUpdates succeeds', async () => {
    vi.useFakeTimers();
    const warnSpy = vi.spyOn(console, 'warn').mockImplementation(() => undefined);
    vi.mocked(commands.discoverCheckModUpdates)
      .mockRejectedValueOnce(new Error('offline'))
      .mockResolvedValueOnce({ items: [] } as never);

    const { rerender } = renderHook(
      ({ gameId }: { gameId: string | null }) => useAutoModUpdateCheck(gameId, true),
      { initialProps: { gameId: 'game-1' as string | null }, wrapper: createWrapper() },
    );

    await act(async () => {
      await vi.advanceTimersByTimeAsync(3_500);
    });
    expect(window.localStorage.getItem('emmm:mod-updates:last-auto-check:game-1')).toBeNull();
    expect(warnSpy).toHaveBeenCalledTimes(1);

    rerender({ gameId: null });
    rerender({ gameId: 'game-1' });

    await act(async () => {
      await vi.advanceTimersByTimeAsync(3_500);
    });
    expect(window.localStorage.getItem('emmm:mod-updates:last-auto-check:game-1')).not.toBeNull();
    warnSpy.mockRestore();
  });

  it('logs listen subscription errors without throwing an unhandled rejection', async () => {
    const errorSpy = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    vi.mocked(listen).mockRejectedValueOnce(new Error('listen failed'));

    renderHook(() => useModUpdates('game-1'), { wrapper: createWrapper() });

    await act(async () => {
      await Promise.resolve();
    });
    expect(errorSpy).toHaveBeenCalledWith(
      'Failed to subscribe to mod update events',
      expect.any(Error),
    );
    errorSpy.mockRestore();
  });
});
