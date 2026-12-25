import { describe, it, expect, vi, afterEach } from 'vitest';
import { queryClient } from './queryClient';
import { QueryClient } from '@tanstack/react-query';

describe('queryClient', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('should be an instance of QueryClient', () => {
    expect(queryClient).toBeInstanceOf(QueryClient);
  });

  it('should have the correct default options configured', () => {
    const defaultOptions = queryClient.getDefaultOptions();
    expect(defaultOptions.queries?.staleTime).toBe(300000); // 5 minutes
    expect(defaultOptions.queries?.retry).toBe(1);
    expect(defaultOptions.queries?.refetchOnWindowFocus).toBe(false);
  });

  it('logs a mutation that has no onError handler', async () => {
    const errorSpy = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    const mutation = queryClient.getMutationCache().build(queryClient, {
      mutationFn: () => Promise.reject(new Error('boom')),
    });
    await mutation.execute(undefined).catch(() => undefined);
    expect(errorSpy).toHaveBeenCalledTimes(1);
  });

  it('does not log when the mutation handles its own error or is marked silent', async () => {
    const errorSpy = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    const handled = queryClient.getMutationCache().build(queryClient, {
      mutationFn: () => Promise.reject(new Error('handled')),
      onError: () => undefined,
    });
    await handled.execute(undefined).catch(() => undefined);
    const silent = queryClient.getMutationCache().build(queryClient, {
      mutationFn: () => Promise.reject(new Error('silent')),
      meta: { silent: true },
    });
    await silent.execute(undefined).catch(() => undefined);
    expect(errorSpy).not.toHaveBeenCalled();
  });
});
