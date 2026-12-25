import { renderHook, waitFor } from '@testing-library/react';
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { useDashboardStats } from './useDashboardStats';
import { invoke } from '@tauri-apps/api/core';
import { createWrapper } from '../../../tests/testing/test-utils';
import type { DashboardPayload } from '../model/dashboard';
import { useAppStore } from '@/app/store';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { createElement, type ReactNode } from 'react';

// Restore real @tanstack/react-query — the global setupTests stub
// replaces useQuery with a no-op, which prevents queryFn from running.
vi.mock('@tanstack/react-query', async () => await vi.importActual('@tanstack/react-query'));

vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(),
}));

describe('useDashboardStats', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    window.localStorage.clear();
    useAppStore.setState({
      activeGameId: null,
      requestedGameId: null,
      startupStoreInitializing: false,
    });
  });

  it('serves persisted snapshot immediately during startup hydration without fetching null', async () => {
    const cachedPayload: DashboardPayload = {
      stats: {
        total_mods: 99,
        enabled_mods: 50,
        disabled_mods: 49,
        favorite_mods: 3,
        total_games: 1,
        total_collections: 2,
        pinned_objects: 1,
      },
      duplicate_waste_bytes: 1024,
      category_distribution: [],
      recent_mods: [],
      object_mod_counts: [],
    };
    window.localStorage.setItem(
      'emmm:dashboard-snapshot:v1',
      JSON.stringify({
        gameId: 'game-1',
        savedAt: Date.now(),
        payload: cachedPayload,
      }),
    );
    useAppStore.setState({
      activeGameId: null,
      requestedGameId: null,
      startupStoreInitializing: true,
    });

    const { result, rerender } = renderHook(() => useDashboardStats(), {
      wrapper: createWrapper,
    });

    expect(result.current.isLoading).toBe(false);
    expect(result.current.data).toEqual(cachedPayload);
    expect(invoke).not.toHaveBeenCalled();

    const freshPayload: DashboardPayload = {
      ...cachedPayload,
      stats: { ...cachedPayload.stats, total_mods: 100 },
    };
    vi.mocked(invoke).mockResolvedValue(freshPayload);
    useAppStore.setState({
      requestedGameId: 'game-1',
      startupStoreInitializing: false,
    });
    rerender();

    await waitFor(() => expect(result.current.data?.stats.total_mods).toBe(100));
    expect(invoke).toHaveBeenCalledTimes(1);
    expect(invoke).toHaveBeenCalledWith('get_dashboard_stats', { gameId: 'game-1' });
  });

  it('does not let a superseded game response overwrite the newer snapshot or transient error clear it', async () => {
    const freshB: DashboardPayload = {
      stats: {
        total_mods: 7,
        enabled_mods: 7,
        disabled_mods: 0,
        favorite_mods: 0,
        total_games: 2,
        total_collections: 0,
        pinned_objects: 0,
      },
      duplicate_waste_bytes: 0,
      category_distribution: [],
      recent_mods: [],
      object_mod_counts: [],
    };
    let resolveA!: (value: DashboardPayload) => void;
    const pendingA = new Promise<DashboardPayload>((resolve) => {
      resolveA = resolve;
    });

    vi.mocked(invoke).mockImplementation((_cmd, args) => {
      const gameId = (args as { gameId: string | null }).gameId;
      if (gameId === 'game-a') return pendingA;
      return Promise.resolve(freshB);
    });

    useAppStore.setState({ activeGameId: 'game-a', requestedGameId: null });
    const { rerender } = renderHook(() => useDashboardStats(), { wrapper: createWrapper });

    useAppStore.setState({ activeGameId: 'game-b', requestedGameId: null });
    rerender();

    await waitFor(() => {
      const stored = JSON.parse(
        window.localStorage.getItem('emmm:dashboard-snapshot:v1') ?? 'null',
      );
      expect(stored?.gameId).toBe('game-b');
    });

    resolveA({ ...freshB, stats: { ...freshB.stats, total_mods: 999 } });
    await Promise.resolve();
    const afterLateResolve = JSON.parse(
      window.localStorage.getItem('emmm:dashboard-snapshot:v1') ?? 'null',
    );
    expect(afterLateResolve?.gameId).toBe('game-b');
    expect(afterLateResolve?.payload?.stats?.total_mods).toBe(7);

    // Transient failure must not erase a valid persisted snapshot.
    vi.mocked(invoke).mockRejectedValueOnce(new Error('SQLITE_BUSY'));
    useAppStore.setState({ activeGameId: 'game-c', requestedGameId: null });
    rerender();
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith('get_dashboard_stats', { gameId: 'game-c' }),
    );
    const afterTransientError = JSON.parse(
      window.localStorage.getItem('emmm:dashboard-snapshot:v1') ?? 'null',
    );
    expect(afterTransientError?.gameId).toBe('game-b');
  });

  it('holds loading state without fetching null while startup store hydration is in flight', async () => {
    useAppStore.setState({
      activeGameId: null,
      requestedGameId: null,
      startupStoreInitializing: true,
    });

    const { result, rerender } = renderHook(() => useDashboardStats(), {
      wrapper: createWrapper,
    });

    expect(result.current.isLoading).toBe(true);
    expect(invoke).not.toHaveBeenCalled();

    vi.mocked(invoke).mockResolvedValue({ marker: 'hydrated-game' });
    useAppStore.setState({
      requestedGameId: 'game-1',
      startupStoreInitializing: false,
    });
    rerender();

    await waitFor(() => expect(result.current.isLoading).toBe(false));
    expect(invoke).toHaveBeenCalledTimes(1);
    expect(invoke).toHaveBeenCalledWith('get_dashboard_stats', { gameId: 'game-1' });
  });

  it('fetches dashboard stats for the selected game', async () => {
    const mockPayload: DashboardPayload = {
      stats: {
        total_mods: 2,
        enabled_mods: 2,
        disabled_mods: 0,
        favorite_mods: 0,
        total_games: 1,
        total_collections: 0,
        pinned_objects: 0,
      },
      duplicate_waste_bytes: 0,
      category_distribution: [],
      recent_mods: [],
      object_mod_counts: [],
    };
    vi.mocked(invoke).mockResolvedValue(mockPayload);

    const { result } = renderHook(() => useDashboardStats(), { wrapper: createWrapper });

    await waitFor(() => {
      expect(result.current.isLoading).toBe(false);
    });

    expect(invoke).toHaveBeenCalledWith('get_dashboard_stats', { gameId: null });
    expect(result.current.data).toEqual(mockPayload);
  });

  it('keeps provisional and authoritative dashboard snapshots in the selected game cache', async () => {
    const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    useAppStore.setState({ activeGameId: null, requestedGameId: 'startup-game' });
    vi.mocked(invoke).mockResolvedValue({ marker: 'startup-dashboard' });
    const { result } = renderHook(() => useDashboardStats(), {
      wrapper: ({ children }: { children: ReactNode }) =>
        createElement(QueryClientProvider, { client: queryClient }, children),
    });
    await waitFor(() => expect(result.current.isLoading).toBe(false));
    expect(queryClient.getQueryData(['dashboard-stats', 'startup-game'])).toEqual({
      marker: 'startup-dashboard',
    });
    expect(queryClient.getQueryData(['dashboard-stats'])).toBeUndefined();
  });
});
