import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { act, renderHook } from '@testing-library/react';
import { createElement, type ReactNode } from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { useAppStore } from '@/app/store';
import { useBrowserStore } from '@/entities/browser';
import { downloadsQueryKey } from './useDownloads';
import { useBrowserSessionSync } from './useBrowserSessionSync';
import type { BrowserDownloadItem } from '../types';

const webviews = vi.hoisted(() => ({
  close: vi.fn().mockResolvedValue(undefined),
  hide: vi.fn().mockResolvedValue(undefined),
  byLabel: new Map<string, { close: () => Promise<void>; hide: () => Promise<void> }>(),
}));

const toastInfo = vi.hoisted(() => vi.fn());

const mockCache = vi.hoisted(() => new Map<string, BrowserDownloadItem[]>());

vi.mock('@tanstack/react-query', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@tanstack/react-query')>();
  return {
    ...actual,
    useQueryClient: () => ({
      getQueryData: (key: readonly unknown[]) => mockCache.get(JSON.stringify(key)),
      setQueryData: (key: readonly unknown[], updater: unknown) => {
        const k = JSON.stringify(key);
        const prev = mockCache.get(k);
        const next =
          typeof updater === 'function'
            ? (updater as (old: BrowserDownloadItem[] | undefined) => BrowserDownloadItem[])(prev)
            : (updater as BrowserDownloadItem[]);
        mockCache.set(k, next);
        return next;
      },
      invalidateQueries: vi.fn(),
    }),
  };
});

vi.mock('@tauri-apps/api/webview', () => ({
  Webview: {
    getByLabel: vi.fn(async (label: string) => webviews.byLabel.get(label) ?? null),
  },
}));

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    browserSaveSessionTabs: vi.fn().mockResolvedValue(undefined),
    browserGetSessionTabs: vi.fn().mockResolvedValue([]),
  },
}));

vi.mock('@/shared/ui/toast', () => ({
  toast: {
    info: (...args: unknown[]) => toastInfo(...args),
    warning: vi.fn(),
    error: vi.fn(),
  },
}));

describe('useBrowserSessionSync', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    webviews.byLabel.clear();
    mockCache.clear();
    useAppStore.setState({ activeGameId: 'game-1' });
    useBrowserStore.setState({
      gameId: 'game-1',
      generation: 1,
      tabs: [
        { id: 'tab-active-dl', url: 'https://example.com/1', title: 'Mod 1' },
        { id: 'tab-idle', url: 'https://example.com/2', title: 'Mod 2' },
      ],
      activeTabId: 'tab-active-dl',
      hiddenActiveDownloadTabs: {},
    });
  });

  it('hides tabs with active downloads instead of closing them on game switch', async () => {
    const closeActive = vi.fn().mockResolvedValue(undefined);
    const hideActive = vi.fn().mockResolvedValue(undefined);
    const closeIdle = vi.fn().mockResolvedValue(undefined);
    const hideIdle = vi.fn().mockResolvedValue(undefined);
    webviews.byLabel.set('tab-active-dl', { close: closeActive, hide: hideActive });
    webviews.byLabel.set('tab-idle', { close: closeIdle, hide: hideIdle });

    const dl: BrowserDownloadItem = {
      id: 'dl-live-1',
      game_id: 'game-1',
      session_id: null,
      filename: 'mod.zip',
      file_path: 'C:/Downloads/mod.zip',
      source_url: 'https://example.com/mod.zip',
      status: 'in_progress',
      bytes_total: 100,
      bytes_received: 40,
      error_msg: null,
      can_resume: true,
      tab_label: 'tab-active-dl',
      queue_order: 1,
      started_at: '2026-12-20T00:00:00Z',
      finished_at: null,
    };
    mockCache.set(JSON.stringify(downloadsQueryKey('game-1')), [dl]);
    const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });

    const wrapper = ({ children }: { children: ReactNode }) =>
      createElement(QueryClientProvider, { client: queryClient }, children);

    const store = useBrowserStore.getState();
    const { rerender } = renderHook(
      ({ gameId }: { gameId: string }) =>
        useBrowserSessionSync({
          activeGameId: gameId,
          tabs: useBrowserStore.getState().tabs,
          activeTabId: useBrowserStore.getState().activeTabId,
          addTab: store.addTab,
          setActiveTab: store.setActiveTab,
          setGameContext: store.setGameContext,
          applyPendingBrowserNavigation: vi.fn(),
          t: ((key: string) => key) as never,
        }),
      { initialProps: { gameId: 'game-1' }, wrapper },
    );

    useAppStore.setState({ activeGameId: 'game-2' });
    await act(async () => {
      rerender({ gameId: 'game-2' });
      await Promise.resolve();
      await Promise.resolve();
    });

    expect(hideActive).toHaveBeenCalledOnce();
    expect(closeActive).not.toHaveBeenCalled();
    expect(closeIdle).toHaveBeenCalledOnce();
    expect(useBrowserStore.getState().hiddenActiveDownloadTabs).toEqual({
      'tab-active-dl': ['dl-live-1'],
    });
    expect(toastInfo).toHaveBeenCalledWith('tabs.active_download_kept_alive');
  });

  it('does not close or hide webviews when rapidly switching A -> B -> A', async () => {
    const closeIdle = vi.fn().mockResolvedValue(undefined);
    const hideIdle = vi.fn().mockResolvedValue(undefined);
    let resolveLookup!: (value: { close: () => Promise<void>; hide: () => Promise<void> }) => void;
    const { Webview } = await import('@tauri-apps/api/webview');
    vi.mocked(Webview.getByLabel).mockImplementation(
      () =>
        new Promise((resolve) => {
          resolveLookup = (value) =>
            resolve(value as unknown as Awaited<ReturnType<typeof Webview.getByLabel>>);
        }),
    );

    const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    const wrapper = ({ children }: { children: ReactNode }) =>
      createElement(QueryClientProvider, { client: queryClient }, children);

    const store = useBrowserStore.getState();
    const applyPending = vi.fn();
    const tFn = ((key: string) => key) as never;
    const { rerender } = renderHook(
      ({ gameId }: { gameId: string }) =>
        useBrowserSessionSync({
          activeGameId: gameId,
          tabs: useBrowserStore.getState().tabs,
          activeTabId: useBrowserStore.getState().activeTabId,
          addTab: store.addTab,
          setActiveTab: store.setActiveTab,
          setGameContext: store.setGameContext,
          applyPendingBrowserNavigation: applyPending,
          t: tFn,
        }),
      { initialProps: { gameId: 'game-1' }, wrapper },
    );

    // Switch A -> B
    useAppStore.setState({ activeGameId: 'game-2' });
    rerender({ gameId: 'game-2' });
    // Rapidly switch B -> A before Webview.getByLabel resolves
    useAppStore.setState({ activeGameId: 'game-1' });
    rerender({ gameId: 'game-1' });

    await act(async () => {
      resolveLookup({ close: closeIdle, hide: hideIdle });
      await Promise.resolve();
      await Promise.resolve();
    });

    expect(closeIdle).not.toHaveBeenCalled();
    expect(hideIdle).not.toHaveBeenCalled();
    expect(toastInfo).not.toHaveBeenCalled();
  });
});
