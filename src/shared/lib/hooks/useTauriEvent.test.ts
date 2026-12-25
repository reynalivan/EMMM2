import { describe, it, expect, vi, beforeEach } from 'vitest';

const { listenMock } = vi.hoisted(() => ({ listenMock: vi.fn() }));
vi.mock('@tauri-apps/api/event', () => ({ listen: listenMock }));
vi.mock('@/shared/lib/appMode', () => ({ isDemoMode: false }));

import { subscribeTauriEvent } from './useTauriEvent';

describe('subscribeTauriEvent', () => {
  beforeEach(() => {
    listenMock.mockReset();
  });

  it('delivers events to the handler until disposed', async () => {
    const unlisten = vi.fn();
    let emit: ((event: { payload: number }) => void) | undefined;
    listenMock.mockImplementation((_name: string, cb: (event: { payload: number }) => void) => {
      emit = cb;
      return Promise.resolve(unlisten);
    });
    const handler = vi.fn();
    const dispose = subscribeTauriEvent<number>('x', handler);
    await Promise.resolve();
    emit?.({ payload: 1 });
    dispose();
    emit?.({ payload: 2 });
    expect(handler).toHaveBeenCalledTimes(1);
    expect(unlisten).toHaveBeenCalledTimes(1);
  });

  it('unlistens immediately when disposed before listen resolves', async () => {
    const unlisten = vi.fn();
    listenMock.mockReturnValue(Promise.resolve(unlisten));
    const dispose = subscribeTauriEvent('x', vi.fn());
    dispose();
    await Promise.resolve();
    await Promise.resolve();
    expect(unlisten).toHaveBeenCalledTimes(1);
  });

  it('only warns when the subscription is rejected', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => undefined);
    listenMock.mockReturnValue(Promise.reject(new Error('denied')));
    const dispose = subscribeTauriEvent('x', vi.fn());
    await Promise.resolve();
    await Promise.resolve();
    expect(warn).toHaveBeenCalledTimes(1);
    expect(() => dispose()).not.toThrow();
    warn.mockRestore();
  });
});
