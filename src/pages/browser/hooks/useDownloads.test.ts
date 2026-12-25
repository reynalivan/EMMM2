import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { act, renderHook } from '@testing-library/react';
import { createElement, type ReactNode } from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { useAppStore } from '@/app/store';
import { useBrowserStore } from '@/entities/browser';
import { commands } from '@/shared/api/tauri/bindings';
import { downloadsQueryKey, mergeDownloadProgress, useDownloads } from './useDownloads';
import type { BrowserDownloadItem, DownloadStatusEvent } from '../types';

const mockState = vi.hoisted(() => ({
  statusListener: null as ((event: { payload: DownloadStatusEvent }) => void) | null,
  sourceRefreshListener: null as
    | ((event: {
        payload: {
          id: string;
          game_id?: string;
          filename?: string;
          mode?: string;
          tab_label?: string;
          url?: string | null;
        };
      }) => void)
    | null,
  closeWebview: vi.fn().mockResolvedValue(undefined),
  toastWithAction: vi.fn(),
  toastError: vi.fn(),
  invalidateQueries: vi.fn(),
  cache: new Map<string, BrowserDownloadItem[]>(),
}));

vi.mock('@tanstack/react-query', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@tanstack/react-query')>();
  return {
    ...actual,
    useQueryClient: () => ({
      setQueryData: (key: readonly unknown[], updater: unknown) => {
        const k = JSON.stringify(key);
        const prev = mockState.cache.get(k);
        const next =
          typeof updater === 'function'
            ? (updater as (old: BrowserDownloadItem[] | undefined) => BrowserDownloadItem[])(prev)
            : (updater as BrowserDownloadItem[]);
        mockState.cache.set(k, next);
        return next;
      },
      getQueryData: (key: readonly unknown[]) => mockState.cache.get(JSON.stringify(key)),
      invalidateQueries: mockState.invalidateQueries,
    }),
  };
});

vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn(async (eventName: string, listener: (event: { payload: never }) => void) => {
    if (eventName === 'browser:download-status') {
      mockState.statusListener = listener as (event: { payload: DownloadStatusEvent }) => void;
    } else if (eventName === 'browser:download-source-refresh-requested') {
      mockState.sourceRefreshListener = listener as typeof mockState.sourceRefreshListener;
    }
    return vi.fn();
  }),
}));

vi.mock('@tauri-apps/api/webview', () => ({
  Webview: { getByLabel: vi.fn(async () => ({ close: mockState.closeWebview })) },
}));

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    browserListDownloads: vi.fn().mockResolvedValue([]),
    browserOpenDownloadSource: vi.fn().mockResolvedValue('browser-tab-source'),
    browserDeleteDownload: vi.fn().mockResolvedValue(undefined),
  },
}));

vi.mock('@/shared/lib/appMode', () => ({ isDemoMode: false }));

vi.mock('@/shared/ui/toast', () => ({
  toast: {
    withAction: (...args: unknown[]) => mockState.toastWithAction(...args),
    error: (...args: unknown[]) => mockState.toastError(...args),
    info: vi.fn(),
  },
}));

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, opts?: Record<string, unknown>) =>
      opts?.filename ? `${key}:${String(opts.filename)}` : key,
  }),
  initReactI18next: { type: '3rdParty', init: vi.fn() },
}));

const terminalDownload: BrowserDownloadItem = {
  id: 'download-1',
  game_id: 'game-1',
  session_id: null,
  filename: 'mod.zip',
  file_path: 'C:/Downloads/mod.zip',
  source_url: 'https://example.com/mod.zip',
  status: 'finished',
  bytes_total: 100,
  bytes_received: 100,
  error_msg: null,
  can_resume: false,
  tab_label: null,
  queue_order: 1,
  started_at: '2026-09-11T00:00:00Z',
  finished_at: '2026-09-11T00:01:00Z',
};

describe('mergeDownloadProgress', () => {
  it.each(['paused', 'requested'] as const)(
    'does not change %s into a running transfer',
    (status) => {
      const download = { ...terminalDownload, status, bytes_received: 10, can_resume: true };
      expect(
        mergeDownloadProgress(download, { id: download.id, bytes_received: 20, bytes_total: 100 }),
      ).toEqual(download);
    },
  );
  it('does not overwrite a terminal download with a late progress event', () => {
    expect(
      mergeDownloadProgress(terminalDownload, {
        id: terminalDownload.id,
        bytes_received: 25,
        bytes_total: 100,
      }),
    ).toEqual(terminalDownload);
  });
});

describe('useDownloads status events', () => {
  beforeEach(() => {
    mockState.statusListener = null;
    mockState.sourceRefreshListener = null;
    mockState.closeWebview.mockReset().mockResolvedValue(undefined);
    mockState.toastWithAction.mockReset();
    mockState.toastError.mockReset();
    mockState.invalidateQueries.mockReset();
    mockState.cache.clear();
    vi.mocked(commands.browserOpenDownloadSource).mockResolvedValue('browser-tab-source');
    vi.mocked(commands.browserDeleteDownload).mockReset().mockResolvedValue(undefined);
    useAppStore.setState({ activeGameId: 'game-1', workspaceView: 'downloads' });
    useBrowserStore.setState({
      gameId: 'game-1',
      generation: 1,
      tabs: [],
      activeTabId: null,
      isDownloadPanelOpen: true,
    });
  });

  const setup = (cachedDownloads: BrowserDownloadItem[]) => {
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });
    mockState.cache.set(JSON.stringify(downloadsQueryKey('game-1')), cachedDownloads);
    const wrapper = ({ children }: { children: ReactNode }) =>
      createElement(QueryClientProvider, { client: queryClient }, children);
    const onOpenDownloads = vi.fn();
    const onOpenDiscover = vi.fn();
    const hook = renderHook(
      () =>
        useDownloads('game-1', {
          showFeedback: true,
          subscribe: true,
          onOpenDownloads,
          onOpenDiscover,
        }),
      { wrapper },
    );
    return { onOpenDownloads, onOpenDiscover, ...hook };
  };

  it('ignores status events belonging to another game_id', async () => {
    setup([{ ...terminalDownload, status: 'in_progress' }]);
    await act(async () => {
      await Promise.resolve();
    });

    act(() => {
      mockState.statusListener?.({
        payload: {
          id: 'download-other',
          game_id: 'game-2',
          status: 'finished',
          filename: 'other.zip',
        },
      });
    });

    const cached = mockState.cache.get(JSON.stringify(downloadsQueryKey('game-1')));
    expect(cached).toHaveLength(1);
    expect(cached?.[0]?.id).toBe('download-1');
    expect(mockState.toastWithAction).not.toHaveBeenCalled();
  });

  it('falls back to cached download filename when status event omits filename', async () => {
    setup([
      { ...terminalDownload, id: 'download-2', filename: 'raiden-skin.zip', status: 'in_progress' },
    ]);
    await act(async () => {
      await Promise.resolve();
    });

    act(() => {
      mockState.statusListener?.({
        payload: {
          id: 'download-2',
          game_id: 'game-1',
          status: 'finished',
        },
      });
    });

    expect(mockState.toastWithAction).toHaveBeenCalledWith(
      'success',
      'downloads.feedback.finished:raiden-skin.zip',
      expect.any(Object),
    );
  });

  it('adopts source tab and switches to browser when openDownloadSource succeeds', async () => {
    const { result } = setup([
      { ...terminalDownload, id: 'download-3', source_url: 'https://example.com/mod/3' },
    ]);
    await act(async () => {
      result.current.openDownloadSource('download-3');
      await Promise.resolve();
      await Promise.resolve();
    });

    expect(commands.browserOpenDownloadSource).toHaveBeenCalledWith('download-3');
    expect(useBrowserStore.getState().tabs).toEqual([
      { id: 'browser-tab-source', url: 'https://example.com/mod/3', title: 'mod.zip' },
    ]);
    expect(useBrowserStore.getState().activeTabId).toBe('browser-tab-source');
    expect(useBrowserStore.getState().isDownloadPanelOpen).toBe(false);
    expect(useAppStore.getState().workspaceView).toBe('browser');
  });

  it('adopts tab_label from browser:download-source-refresh-requested and ignores mismatched game', async () => {
    const { onOpenDiscover } = setup([terminalDownload]);
    await act(async () => {
      await Promise.resolve();
    });

    await act(async () => {
      mockState.sourceRefreshListener?.({
        payload: {
          id: 'dl-other',
          game_id: 'game-2',
          filename: 'ignored.zip',
          mode: 'opened_source',
          tab_label: 'browser-tab-other',
          url: 'https://example.com/other',
        },
      });
      await Promise.resolve();
    });
    expect(useBrowserStore.getState().tabs).toEqual([]);

    await act(async () => {
      mockState.sourceRefreshListener?.({
        payload: {
          id: 'dl-1',
          game_id: 'game-1',
          filename: 'fresh.zip',
          mode: 'opened_source',
          tab_label: 'browser-tab-fresh',
          url: 'https://example.com/fresh',
        },
      });
      await Promise.resolve();
    });

    expect(useBrowserStore.getState().tabs).toEqual([
      { id: 'browser-tab-fresh', url: 'https://example.com/fresh', title: 'fresh.zip' },
    ]);
    const toastAction = mockState.toastWithAction.mock.calls[0]?.[2] as { onClick: () => void };
    toastAction.onClick();
    expect(useBrowserStore.getState().activeTabId).toBe('browser-tab-fresh');
    expect(onOpenDiscover).toHaveBeenCalledOnce();
  });

  it('closes hidden background webview when another game active download finishes', async () => {
    useBrowserStore.getState().markHiddenActiveDownloadTab('tab-bg-1', ['dl-bg-1']);
    setup([terminalDownload]);
    await act(async () => {
      await Promise.resolve();
    });

    await act(async () => {
      mockState.statusListener?.({
        payload: {
          id: 'dl-bg-1',
          game_id: 'game-2',
          status: 'finished',
          filename: 'bg.zip',
        },
      });
      await Promise.resolve();
    });

    expect(mockState.closeWebview).toHaveBeenCalledOnce();
    expect(useBrowserStore.getState().hiddenActiveDownloadTabs).toEqual({});
  });

  it('clears imported, failed, canceled, and missing-file rows while keeping intact finished files', async () => {
    const { result } = setup([]);
    const items: BrowserDownloadItem[] = [
      { ...terminalDownload, id: 'dl-intact', status: 'finished', file_missing: false },
      { ...terminalDownload, id: 'dl-missing', status: 'finished', file_missing: true },
      { ...terminalDownload, id: 'dl-imported', status: 'imported' },
      { ...terminalDownload, id: 'dl-failed', status: 'failed' },
      { ...terminalDownload, id: 'dl-canceled', status: 'canceled' },
    ];

    await act(async () => {
      result.current.clearFinishedDownloads(items);
      await Promise.resolve();
    });

    expect(commands.browserDeleteDownload).toHaveBeenCalledTimes(4);
    expect(commands.browserDeleteDownload).not.toHaveBeenCalledWith('dl-intact', false);
    expect(commands.browserDeleteDownload).toHaveBeenCalledWith('dl-missing', false);
    expect(commands.browserDeleteDownload).toHaveBeenCalledWith('dl-imported', false);
    expect(commands.browserDeleteDownload).toHaveBeenCalledWith('dl-failed', false);
    expect(commands.browserDeleteDownload).toHaveBeenCalledWith('dl-canceled', false);
    expect(mockState.toastError).not.toHaveBeenCalled();
    expect(mockState.invalidateQueries).toHaveBeenCalledWith(
      expect.objectContaining({ queryKey: ['browser-downloads'] }),
    );
  });

  it('invalidates browserDownloads and toasts error on partial clearFinishedDownloads failure', async () => {
    vi.mocked(commands.browserDeleteDownload)
      .mockResolvedValueOnce(undefined)
      .mockRejectedValueOnce(new Error('delete failed'))
      .mockResolvedValueOnce(undefined);
    const { result } = setup([]);
    const items: BrowserDownloadItem[] = [
      { ...terminalDownload, id: 'dl-1', status: 'imported' },
      { ...terminalDownload, id: 'dl-2', status: 'failed' },
      { ...terminalDownload, id: 'dl-3', status: 'canceled' },
    ];

    await act(async () => {
      result.current.clearFinishedDownloads(items);
      await Promise.resolve();
      await Promise.resolve();
    });

    expect(commands.browserDeleteDownload).toHaveBeenCalledTimes(3);
    expect(mockState.toastError).toHaveBeenCalledOnce();
    expect(mockState.invalidateQueries).toHaveBeenCalledWith(
      expect.objectContaining({ queryKey: ['browser-downloads'] }),
    );
  });
});
