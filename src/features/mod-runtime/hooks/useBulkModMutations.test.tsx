import React from 'react';
import { QueryClient, QueryClientProvider, type InfiniteData } from '@tanstack/react-query';
import { act, renderHook, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { useAppStore } from '@/app/store';
import type { WorkspaceExplorerPage, WorkspaceExplorerQuery } from '@/entities/workspace';
import { workspaceKeys } from '@/features/workspace-runtime/@x/mod-runtime';
import { useBulkFavorite, useBulkToggle } from './useBulkModMutations';

const mocks = vi.hoisted(() => ({
  bulkToggleMods: vi.fn(),
  bulkToggleFavorite: vi.fn(),
  applyRuntimeEffects: vi.fn(),
  buildWorkspacePathRewritesDescriptor: vi.fn(() => ({})),
  cancelRuntimeDescriptorQueries: vi.fn(),
  publishRuntimeDescriptor: vi.fn(),
  ensureWorkspaceProjectionListener: vi.fn(),
  scheduleWorkspaceSwitchRefresh: vi.fn(),
  toastSuccess: vi.fn(
    (_message: string, _duration?: number) =>
      `favorite-toast-${mocks.toastSuccess.mock.calls.length}`,
  ),
  removeToast: vi.fn((_id: string) => undefined),
}));

vi.mock('@tanstack/react-query', async () =>
  vi.importActual<typeof import('@tanstack/react-query')>('@tanstack/react-query'),
);

vi.mock('../../../shared/api/tauri/bindings', () => ({
  sparse: (value: unknown) => value,
  commands: {
    bulkToggleMods: (...args: unknown[]) => mocks.bulkToggleMods(...args),
    bulkToggleFavorite: (...args: unknown[]) => mocks.bulkToggleFavorite(...args),
  },
}));

vi.mock('@/features/workspace-runtime/@x/mod-runtime', async (importOriginal) => {
  const actual =
    await importOriginal<typeof import('@/features/workspace-runtime/@x/mod-runtime')>();
  return {
    ...actual,
    applyRuntimeEffects: (...args: unknown[]) => mocks.applyRuntimeEffects(...args),
    buildRuntimeMutationDescriptor: vi.fn(() => ({})),
    buildWorkspacePathRewritesDescriptor: mocks.buildWorkspacePathRewritesDescriptor,
    collectionReferenceImpactRefreshEvents: vi.fn(() => []),
    notifyCollectionReferenceImpact: vi.fn(),
    openFileInUseRetryDialog: vi.fn(() => false),
    openBulkFileLockErrorDialog: vi.fn(() => false),
    openBulkFileInUseRetryDialog: vi.fn(() => false),
    nextWorkspaceIntentRevision: vi.fn(() => 123),
    ensureWorkspaceProjectionListener: (...args: unknown[]) =>
      mocks.ensureWorkspaceProjectionListener(...args),
    scheduleWorkspaceSwitchRefresh: (...args: unknown[]) =>
      mocks.scheduleWorkspaceSwitchRefresh(...args),
  };
});

vi.mock('@/shared/lib/queryRefresh', () => ({
  cancelRuntimeDescriptorQueries: (...args: unknown[]) =>
    mocks.cancelRuntimeDescriptorQueries(...args),
  publishRuntimeDescriptor: (...args: unknown[]) => mocks.publishRuntimeDescriptor(...args),
}));

vi.mock('@/shared/ui/toast', () => ({
  toast: {
    success: (message: string, duration?: number) => mocks.toastSuccess(message, duration),
    error: vi.fn(),
    info: vi.fn(),
  },
  useToastStore: {
    getState: () => ({ removeToast: (id: string) => mocks.removeToast(id) }),
  },
}));

vi.mock('../../../shared/lib/committedMutationWarning', () => ({
  notifyCommittedMutationSyncWarning: vi.fn(),
}));

const bulkResult = {
  success: ['E:/Mods/Blue'],
  failures: [],
  cancelled: false,
  processed_count: 1,
  unprocessed_count: 0,
  collection_impact: { changed_collection_ids: [], stale_collection_ids: [] },
  path_rewrites: [],
  sync_warning: null,
  runtime_sync_generation: 4,
};

function wrapper({ children }: { children: React.ReactNode }) {
  return React.createElement(
    QueryClientProvider,
    { client: new QueryClient({ defaultOptions: { mutations: { retry: false } } }) },
    children,
  );
}

describe('bulk mod mutations', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    useAppStore.setState({ activeGameId: 'game-1' });
    mocks.cancelRuntimeDescriptorQueries.mockResolvedValue(undefined);
    mocks.publishRuntimeDescriptor.mockResolvedValue(undefined);
    mocks.ensureWorkspaceProjectionListener.mockResolvedValue(true);
    mocks.scheduleWorkspaceSwitchRefresh.mockResolvedValue(undefined);
  });

  it('assigns a unique operation ID to the backend batch', async () => {
    mocks.bulkToggleMods.mockResolvedValue(bulkResult);
    const { result } = renderHook(() => useBulkToggle(), { wrapper });

    await act(async () => {
      await result.current.mutateAsync({
        gameId: 'game-1',
        paths: ['E:/Mods/DISABLED Blue'],
        enable: true,
      });
    });

    expect(mocks.ensureWorkspaceProjectionListener).toHaveBeenCalledTimes(1);
    expect(mocks.bulkToggleMods).toHaveBeenCalledWith(
      'game-1',
      ['E:/Mods/DISABLED Blue'],
      true,
      expect.stringMatching(/^toggle-[0-9a-f-]+$/),
      123,
      null,
      null,
    );
    expect(mocks.scheduleWorkspaceSwitchRefresh).toHaveBeenCalledWith(
      expect.any(QueryClient),
      expect.objectContaining({
        gameId: 'game-1',
        affectedPaths: ['E:/Mods/Blue'],
      }),
    );
  });

  it('updates the favorite cache before the backend request completes', async () => {
    const queryClient = new QueryClient({ defaultOptions: { mutations: { retry: false } } });
    const query: WorkspaceExplorerQuery = {
      game_id: 'game-1',
      explorer_sub_path: null,
      search_query: null,
      sort_field: 'name',
      sort_order: 'asc',
      safety_filter: 'all',
    };
    const page = {
      items: [{ path: 'E:/Mods/Blue', is_favorite: false }],
      next_cursor: null,
      total_matching: 1,
      query_fingerprint: 'fingerprint',
      listing_revision: 'revision',
    } as WorkspaceExplorerPage;
    const queryKey = workspaceKeys.explorerPages(query);
    queryClient.setQueryData<InfiniteData<WorkspaceExplorerPage, string | null>>(queryKey, {
      pages: [page],
      pageParams: [null],
    });
    let resolveFavorite!: (result: typeof bulkResult) => void;
    mocks.bulkToggleFavorite.mockReturnValue(
      new Promise<typeof bulkResult>((resolve) => {
        resolveFavorite = resolve;
      }),
    );
    const wrapperWithCache = ({ children }: { children: React.ReactNode }) =>
      React.createElement(QueryClientProvider, { client: queryClient }, children);
    const { result } = renderHook(() => useBulkFavorite(), { wrapper: wrapperWithCache });

    act(() => {
      result.current.mutate({
        gameId: 'game-1',
        folderPaths: ['E:/Mods/Blue'],
        favorite: true,
      });
    });

    await waitFor(() => {
      expect(
        queryClient.getQueryData<InfiniteData<WorkspaceExplorerPage, string | null>>(queryKey)
          ?.pages[0].items[0].is_favorite,
      ).toBe(true);
    });

    await act(async () => {
      resolveFavorite(bulkResult);
      await waitFor(() => expect(result.current.isSuccess).toBe(true));
    });
  });

  it('rolls back the optimistic favorite when the backend rejects the request', async () => {
    const queryClient = new QueryClient({ defaultOptions: { mutations: { retry: false } } });
    const query: WorkspaceExplorerQuery = {
      game_id: 'game-1',
      explorer_sub_path: null,
      search_query: null,
      sort_field: 'name',
      sort_order: 'asc',
      safety_filter: 'all',
    };
    const page = {
      items: [{ path: 'E:/Mods/Blue', is_favorite: false }],
      next_cursor: null,
      total_matching: 1,
      query_fingerprint: 'fingerprint',
      listing_revision: 'revision',
    } as WorkspaceExplorerPage;
    const queryKey = workspaceKeys.explorerPages(query);
    queryClient.setQueryData<InfiniteData<WorkspaceExplorerPage, string | null>>(queryKey, {
      pages: [page],
      pageParams: [null],
    });
    let rejectFavorite!: (error: Error) => void;
    mocks.bulkToggleFavorite.mockReturnValue(
      new Promise<typeof bulkResult>((_resolve, reject) => {
        rejectFavorite = reject;
      }),
    );
    const wrapperWithCache = ({ children }: { children: React.ReactNode }) =>
      React.createElement(QueryClientProvider, { client: queryClient }, children);
    const { result } = renderHook(() => useBulkFavorite(), { wrapper: wrapperWithCache });

    act(() => {
      result.current.mutate({
        gameId: 'game-1',
        folderPaths: ['E:/Mods/Blue'],
        favorite: true,
      });
    });

    await waitFor(() => {
      expect(
        queryClient.getQueryData<InfiniteData<WorkspaceExplorerPage, string | null>>(queryKey)
          ?.pages[0].items[0].is_favorite,
      ).toBe(true);
    });
    await act(async () => {
      rejectFavorite(new Error('favorite write failed'));
      await waitFor(() => expect(result.current.isError).toBe(true));
    });
    expect(
      queryClient.getQueryData<InfiniteData<WorkspaceExplorerPage, string | null>>(queryKey)
        ?.pages[0].items[0].is_favorite,
    ).toBe(false);
  });

  it('serializes repeated favorite clicks, keeps the last choice, and toasts before refresh', async () => {
    const queryClient = new QueryClient({ defaultOptions: { mutations: { retry: false } } });
    const query: WorkspaceExplorerQuery = {
      game_id: 'game-1',
      explorer_sub_path: null,
      search_query: null,
      sort_field: 'name',
      sort_order: 'asc',
      safety_filter: 'all',
    };
    const page = {
      items: [{ path: 'E:/Mods/Blue', is_favorite: false }],
      next_cursor: null,
      total_matching: 1,
      query_fingerprint: 'fingerprint',
      listing_revision: 'revision',
    } as WorkspaceExplorerPage;
    const queryKey = workspaceKeys.explorerPages(query);
    queryClient.setQueryData<InfiniteData<WorkspaceExplorerPage, string | null>>(queryKey, {
      pages: [page],
      pageParams: [null],
    });
    const finishCommands: Array<(result: typeof bulkResult) => void> = [];
    mocks.bulkToggleFavorite.mockImplementation(
      () =>
        new Promise<typeof bulkResult>((resolve) => {
          finishCommands.push(resolve);
        }),
    );
    let finishRefresh!: () => void;
    mocks.publishRuntimeDescriptor.mockReturnValue(
      new Promise<void>((resolve) => {
        finishRefresh = resolve;
      }),
    );
    const wrapperWithCache = ({ children }: { children: React.ReactNode }) =>
      React.createElement(QueryClientProvider, { client: queryClient }, children);
    const { result } = renderHook(() => useBulkFavorite(), { wrapper: wrapperWithCache });

    act(() => {
      result.current.mutate({ gameId: 'game-1', folderPaths: ['E:/Mods/Blue'], favorite: true });
      result.current.mutate({ gameId: 'game-1', folderPaths: ['E:/Mods/Blue'], favorite: false });
    });

    await waitFor(() => {
      expect(mocks.bulkToggleFavorite).toHaveBeenCalledTimes(1);
      expect(mocks.toastSuccess).toHaveBeenCalledTimes(2);
      expect(
        queryClient.getQueryData<InfiniteData<WorkspaceExplorerPage, string | null>>(queryKey)
          ?.pages[0].items[0].is_favorite,
      ).toBe(false);
    });

    await act(async () => {
      finishCommands[0]?.(bulkResult);
      await waitFor(() => expect(mocks.publishRuntimeDescriptor).toHaveBeenCalledTimes(1));
      finishRefresh();
      await waitFor(() => expect(mocks.bulkToggleFavorite).toHaveBeenCalledTimes(2));
    });

    await act(async () => {
      finishCommands[1]?.(bulkResult);
      await waitFor(() => expect(mocks.toastSuccess).toHaveBeenCalledTimes(2));
      expect(mocks.publishRuntimeDescriptor).toHaveBeenCalledTimes(2);
    });
    expect(mocks.bulkToggleFavorite).toHaveBeenNthCalledWith(1, 'game-1', ['E:/Mods/Blue'], true);
    expect(mocks.bulkToggleFavorite).toHaveBeenNthCalledWith(2, 'game-1', ['E:/Mods/Blue'], false);

    await act(async () => {
      finishRefresh();
    });
  });

  it('does not publish a stale batch into the newly active game', async () => {
    let complete: ((value: typeof bulkResult) => void) | undefined;
    mocks.bulkToggleMods.mockReturnValue(
      new Promise<typeof bulkResult>((resolve) => {
        complete = resolve;
      }),
    );
    const { result } = renderHook(() => useBulkToggle(), { wrapper });

    let pending!: Promise<unknown>;
    act(() => {
      pending = result.current.mutateAsync({
        gameId: 'game-1',
        paths: ['E:/Mods/DISABLED Blue'],
        enable: true,
      });
    });
    useAppStore.setState({ activeGameId: 'game-2' });
    await act(async () => {
      complete?.(bulkResult);
      await pending;
    });

    expect(mocks.applyRuntimeEffects).not.toHaveBeenCalled();
    expect(mocks.publishRuntimeDescriptor).not.toHaveBeenCalled();
  });

  it.each([
    { name: 'an unchanged batch', reported: [] },
    {
      name: 'a mixed changed/no-op batch',
      reported: [{ old_path: 'E:/Mods/DISABLED Blue', new_path: 'E:/Mods/Blue' }],
    },
  ])('applies only backend-reported rewrites for $name', async ({ reported }) => {
    mocks.bulkToggleMods.mockResolvedValue({
      ...bulkResult,
      success: ['E:/Mods/Blue', 'E:/Mods/Red'],
      path_rewrites: reported,
    });
    const { result } = renderHook(() => useBulkToggle(), { wrapper });

    await act(async () => {
      await result.current.mutateAsync({
        gameId: 'game-1',
        paths: ['E:/Mods/DISABLED Blue', 'E:/Mods/Red'],
        enable: true,
      });
    });

    expect(mocks.buildWorkspacePathRewritesDescriptor).toHaveBeenCalledWith(reported, []);
  });

  it('settles the mutation without waiting for background cache revalidation', async () => {
    let finishRefresh!: () => void;
    mocks.bulkToggleMods.mockResolvedValue(bulkResult);
    mocks.scheduleWorkspaceSwitchRefresh.mockReturnValue(
      new Promise<void>((resolve) => {
        finishRefresh = resolve;
      }),
    );
    const { result } = renderHook(() => useBulkToggle(), { wrapper });

    await act(async () => {
      await result.current.mutateAsync({
        gameId: 'game-1',
        paths: ['E:/Mods/DISABLED Blue'],
        enable: true,
      });
    });

    expect(result.current.isPending).toBe(false);
    expect(mocks.applyRuntimeEffects.mock.invocationCallOrder[0]).toBeLessThan(
      mocks.scheduleWorkspaceSwitchRefresh.mock.invocationCallOrder[0],
    );
    await waitFor(() => expect(mocks.scheduleWorkspaceSwitchRefresh).toHaveBeenCalled());
    finishRefresh();
  });

  it('rejects overlapping parallel bulk toggle calls until the first settles', async () => {
    let finishFirst!: (value: typeof bulkResult) => void;
    mocks.bulkToggleMods.mockReturnValueOnce(
      new Promise<typeof bulkResult>((resolve) => {
        finishFirst = resolve;
      }),
    );
    const { result } = renderHook(() => useBulkToggle(), { wrapper });

    let firstPromise!: Promise<unknown>;
    let secondError: unknown;
    await act(async () => {
      firstPromise = result.current.mutateAsync({
        gameId: 'game-1',
        paths: ['E:/Mods/DISABLED Blue'],
        enable: true,
      });
      await Promise.resolve();
      try {
        await result.current.mutateAsync({
          gameId: 'game-1',
          paths: ['E:/Mods/DISABLED Blue'],
          enable: false,
        });
      } catch (err) {
        secondError = err;
      }
    });

    expect(secondError).toBeInstanceOf(Error);
    expect(mocks.bulkToggleMods).toHaveBeenCalledTimes(1);

    await act(async () => {
      finishFirst(bulkResult);
      await firstPromise;
    });

    mocks.bulkToggleMods.mockResolvedValueOnce(bulkResult);
    await act(async () => {
      await result.current.mutateAsync({
        gameId: 'game-1',
        paths: ['E:/Mods/Blue'],
        enable: false,
      });
    });
    expect(mocks.bulkToggleMods).toHaveBeenCalledTimes(2);
  });
});
