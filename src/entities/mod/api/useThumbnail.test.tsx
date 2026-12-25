import { renderHook, waitFor } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import type { ReactNode } from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { useThumbnail } from './useThumbnail';

const mocks = vi.hoisted(() => ({ getModThumbnails: vi.fn() }));

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: { getModThumbnails: mocks.getModThumbnails },
}));
vi.mock('@/shared/lib/utils', () => ({
  getFileUrl: (path: string) => `file://${path}`,
}));

function wrapper() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return ({ children }: { children: ReactNode }) => (
    <QueryClientProvider client={client}>{children}</QueryClientProvider>
  );
}

describe('useThumbnail', () => {
  beforeEach(() => {
    mocks.getModThumbnails.mockReset();
  });

  it('coalesces concurrent requests into one batch call and keeps result order', async () => {
    mocks.getModThumbnails.mockResolvedValue(['/t/a.webp', null, '/t/c.webp']);
    const Wrapper = wrapper();

    const a = renderHook(() => useThumbnail('g1', '/mods/a'), { wrapper: Wrapper });
    const b = renderHook(() => useThumbnail('g1', '/mods/b'), { wrapper: Wrapper });
    const c = renderHook(() => useThumbnail('g1', '/mods/c'), { wrapper: Wrapper });

    await waitFor(() => expect(a.result.current.isSuccess).toBe(true));
    await waitFor(() => expect(c.result.current.isSuccess).toBe(true));

    expect(mocks.getModThumbnails).toHaveBeenCalledTimes(1);
    expect(mocks.getModThumbnails).toHaveBeenCalledWith('g1', ['/mods/a', '/mods/b', '/mods/c']);
    expect(a.result.current.data).toBe('file:///t/a.webp');
    expect(b.result.current.data).toBeNull();
    expect(c.result.current.data).toBe('file:///t/c.webp');
  });

  it('splits batches larger than the backend limit', async () => {
    mocks.getModThumbnails.mockImplementation(async (_game: string, paths: string[]) =>
      paths.map(() => null),
    );
    const Wrapper = wrapper();
    const hooks = Array.from({ length: 70 }, (_, i) =>
      renderHook(() => useThumbnail('g1', `/mods/${i}`), { wrapper: Wrapper }),
    );

    await waitFor(() => expect(hooks[69].result.current.isSuccess).toBe(true));

    expect(mocks.getModThumbnails).toHaveBeenCalledTimes(2);
    expect(mocks.getModThumbnails.mock.calls[0][1]).toHaveLength(64);
    expect(mocks.getModThumbnails.mock.calls[1][1]).toHaveLength(6);
  });

  it('surfaces batch failures as query errors', async () => {
    mocks.getModThumbnails.mockRejectedValue(new Error('boom'));
    const { result } = renderHook(() => useThumbnail('g1', '/mods/x'), { wrapper: wrapper() });

    await waitFor(() => expect(result.current.isError).toBe(true), { timeout: 4000 });
  });
});
