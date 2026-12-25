import { act, renderHook, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { useDeferredGameReload } from './useDeferredGameReload';

const mocks = vi.hoisted(() => ({
  getPendingGameReload: vi.fn(),
  getReloadKey: vi.fn(),
  dismissPendingGameReload: vi.fn(),
  reloadGameConfigConfirmed: vi.fn(),
  listen: vi.fn(),
  toastSuccess: vi.fn(),
  toastInfo: vi.fn(),
  toastWarning: vi.fn(),
  toastError: vi.fn(),
}));

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    getPendingGameReload: mocks.getPendingGameReload,
    getReloadKey: mocks.getReloadKey,
    dismissPendingGameReload: mocks.dismissPendingGameReload,
    reloadGameConfigConfirmed: mocks.reloadGameConfigConfirmed,
  },
}));

vi.mock('@tauri-apps/api/event', () => ({
  listen: mocks.listen,
}));

vi.mock('@/shared/lib/appMode', () => ({
  isDemoMode: false,
}));

vi.mock('@/shared/ui/toast', () => ({
  toast: {
    success: mocks.toastSuccess,
    info: mocks.toastInfo,
    warning: mocks.toastWarning,
    error: mocks.toastError,
  },
}));

describe('useDeferredGameReload', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mocks.getPendingGameReload.mockResolvedValue(true);
    mocks.getReloadKey.mockResolvedValue('F9');
    mocks.listen.mockResolvedValue(() => undefined);
  });

  it('does not re-subscribe listener when reload binding resolves to non-F10', async () => {
    const { result } = renderHook(({ gameId }) => useDeferredGameReload(gameId), {
      initialProps: { gameId: 'gimi' },
    });

    await waitFor(() => expect(result.current.reloadBinding).toBe('F9'));
    expect(mocks.listen).toHaveBeenCalledTimes(1);
    expect(mocks.getReloadKey).toHaveBeenCalledTimes(1);
  });

  it('resets reload binding to F10 on game switch when getReloadKey fails', async () => {
    const { result, rerender } = renderHook(({ gameId }) => useDeferredGameReload(gameId), {
      initialProps: { gameId: 'gimi' },
    });
    await waitFor(() => expect(result.current.reloadBinding).toBe('F9'));

    mocks.getReloadKey.mockRejectedValueOnce(new Error('missing d3dx.ini'));
    rerender({ gameId: 'zzmi' });

    await waitFor(() => expect(result.current.reloadBinding).toBe('F10'));
  });

  it('handles all reloadGameConfigConfirmed outcomes and formats IPC errors', async () => {
    const { result } = renderHook(() => useDeferredGameReload('gimi'));
    await waitFor(() => expect(result.current.isPendingReload).toBe(true));

    mocks.reloadGameConfigConfirmed.mockResolvedValueOnce({
      status: 'confirmed_by_user_ini',
      binding: 'F9',
    });
    await act(async () => {
      await result.current.reloadGameNow();
    });
    expect(result.current.isPendingReload).toBe(false);
    expect(mocks.toastSuccess).toHaveBeenCalledTimes(1);

    mocks.reloadGameConfigConfirmed.mockResolvedValueOnce({
      status: 'sent_unconfirmed',
      binding: 'F9',
    });
    await act(async () => {
      await result.current.reloadGameNow();
    });
    expect(mocks.toastInfo).toHaveBeenCalledTimes(1);

    mocks.reloadGameConfigConfirmed.mockResolvedValueOnce({
      status: 'game_not_running',
    });
    await act(async () => {
      await result.current.reloadGameNow();
    });
    expect(mocks.toastWarning).toHaveBeenCalledTimes(1);

    mocks.reloadGameConfigConfirmed.mockResolvedValueOnce({
      status: 'elevation_blocked_manual_required',
      binding: 'F9',
      message: 'Focus blocked',
    });
    await act(async () => {
      await result.current.reloadGameNow();
    });
    expect(mocks.toastWarning).toHaveBeenCalledWith('Focus blocked');

    mocks.reloadGameConfigConfirmed.mockRejectedValueOnce({
      type: 'Validation',
      details: 'bad config',
    });
    await act(async () => {
      await result.current.reloadGameNow();
    });
    expect(mocks.toastError).toHaveBeenCalledTimes(1);
    expect(mocks.toastError.mock.calls[0]?.[0]).not.toBe('[object Object]');
  });
});
