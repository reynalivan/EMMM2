import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { act, renderHook } from '@testing-library/react';
import { createElement, type ReactNode } from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { downloadsQueryKey, mergeDownloadProgress, useDownloads } from './useDownloads';
import type { BrowserDownloadItem, DownloadStatusEvent } from '../types';

const mockState = vi.hoisted(() => ({
  statusListener: null as ((event: { payload: DownloadStatusEvent }) => void) | null,
  toastWithAction: vi.fn(),
  toastError: vi.fn(),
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
      invalidateQueries: vi.fn(),
    }),
  };
});

vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn(async (eventName: string, listener: (event: { payload: never }) => void) => {
    if (eventName === 'browser:download-status') {
      mockState.statusListener = listener as (event: { payload: DownloadStatusEvent }) => void;
    }
    return vi.fn();
  }),
}));

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    browserListDownloads: vi.fn().mockResolvedValue([]),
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
    mockState.toastWithAction.mockReset();
    mockState.toastError.mockReset();
    mockState.cache.clear();
  });

  const setup = (cachedDownloads: BrowserDownloadItem[]) => {
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });
    mockState.cache.set(JSON.stringify(downloadsQueryKey('game-1')), cachedDownloads);
    const wrapper = ({ children }: { children: ReactNode }) =>
      createElement(QueryClientProvider, { client: queryClient }, children);
    const onOpenDownloads = vi.fn();
    renderHook(
      () =>
        useDownloads('game-1', {
          showFeedback: true,
          subscribe: true,
          onOpenDownloads,
        }),
      { wrapper },
    );
    return { onOpenDownloads };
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
});
