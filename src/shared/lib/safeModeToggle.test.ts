import { QueryClient } from '@tanstack/react-query';
import { describe, expect, it, vi } from 'vitest';
import { toggleRuntimeSafeMode } from './safeModeToggle';

const { toggleSafeModeMock } = vi.hoisted(() => ({
  toggleSafeModeMock: vi.fn(),
}));

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    toggleSafeMode: toggleSafeModeMock,
  },
}));

describe('toggleRuntimeSafeMode', () => {
  it('cancels in-flight queries and refreshes workspace + settings caches on toggle', async () => {
    toggleSafeModeMock.mockResolvedValueOnce(true);
    const queryClient = new QueryClient();
    const cancelSpy = vi.spyOn(queryClient, 'cancelQueries').mockResolvedValue();
    const invalidateSpy = vi.spyOn(queryClient, 'invalidateQueries').mockResolvedValue();

    const next = await toggleRuntimeSafeMode(queryClient, 'game-1');

    expect(next).toBe(true);
    expect(toggleSafeModeMock).toHaveBeenCalledWith('game-1');
    expect(cancelSpy).toHaveBeenCalled();
    expect(invalidateSpy).toHaveBeenCalled();
    const invalidatedRoots = invalidateSpy.mock.calls.map((call) => call[0]?.queryKey);
    expect(invalidatedRoots.some((key) => Array.isArray(key) && key[0] === 'settings')).toBe(true);
    expect(invalidatedRoots.some((key) => Array.isArray(key) && key[0] === 'v2-collections')).toBe(
      true,
    );
  });
});
