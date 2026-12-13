import { act, renderHook } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useBulkProgress, type BulkProgressPayload } from './useBulkProgress';

const eventState = vi.hoisted(() => ({
  listener: null as ((event: { payload: BulkProgressPayload }) => void) | null,
  unlisten: vi.fn(),
  deferredResolve: null as ((fn: () => void) => void) | null,
  useDeferred: false,
}));

vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn((_event: string, listener: (event: { payload: BulkProgressPayload }) => void) => {
    eventState.listener = listener;
    if (eventState.useDeferred) {
      return new Promise<() => void>((resolve) => {
        eventState.deferredResolve = resolve;
      });
    }
    return Promise.resolve(eventState.unlisten);
  }),
}));

vi.mock('@/shared/lib/appMode', () => ({ isDemoMode: false }));

describe('useBulkProgress', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    eventState.listener = null;
    eventState.unlisten = vi.fn();
    eventState.deferredResolve = null;
    eventState.useDeferred = false;
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it('does not let an older completion timer hide a newer operation', async () => {
    const { result } = renderHook(() => useBulkProgress());
    await act(async () => {
      await Promise.resolve();
    });
    expect(eventState.listener).not.toBeNull();

    act(() => {
      eventState.listener?.({
        payload: {
          operation_id: 'toggle-old',
          cancellable: true,
          label: 'old',
          current: 1,
          total: 1,
          active: true,
        },
      });
      eventState.listener?.({
        payload: {
          operation_id: 'toggle-new',
          cancellable: true,
          label: 'new',
          current: 0,
          total: 2,
          active: true,
        },
      });
      vi.advanceTimersByTime(1_500);
    });

    expect(result.current.operation_id).toBe('toggle-new');
    expect(result.current.active).toBe(true);
  });

  it('invokes unlisten immediately if unmounted before listen resolves and clears hide timer', async () => {
    eventState.useDeferred = true;
    const { unmount } = renderHook(() => useBulkProgress());

    unmount();

    await act(async () => {
      eventState.deferredResolve?.(eventState.unlisten);
      await Promise.resolve();
    });

    expect(eventState.unlisten).toHaveBeenCalledTimes(1);
  });

  it('clears pending auto-hide timer on unmount', async () => {
    const clearTimeoutSpy = vi.spyOn(globalThis, 'clearTimeout');
    const { unmount } = renderHook(() => useBulkProgress());
    await act(async () => {
      await Promise.resolve();
    });

    act(() => {
      eventState.listener?.({
        payload: {
          operation_id: 'toggle-done',
          cancellable: false,
          label: 'done',
          current: 1,
          total: 1,
          active: true,
        },
      });
    });

    unmount();
    expect(clearTimeoutSpy).toHaveBeenCalled();
    clearTimeoutSpy.mockRestore();
  });
});
