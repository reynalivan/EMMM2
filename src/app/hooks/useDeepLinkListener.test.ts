import { describe, expect, it, vi, beforeEach } from 'vitest';
import { renderHook, waitFor } from '@testing-library/react';
import { useDeepLinkListener } from './useDeepLinkListener';

const mocks = vi.hoisted(() => ({
  takePendingDeepLink: vi.fn(),
  settingsState: {
    settings: undefined as
      { games: Array<{ id: string; name: string; game_type: number }> } | undefined,
    isLoading: true,
  },
  storeState: {
    activeGameId: null as string | null,
    setActiveGameId: vi.fn(),
    setWorkspaceView: vi.fn(),
    openDiscoverModTarget: vi.fn(),
  },
}));

vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn().mockResolvedValue(vi.fn()),
}));

vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (k: string) => k }),
}));

vi.mock('@/entities/settings', () => ({
  useSettings: () => mocks.settingsState,
  useSettingsValue: () => mocks.settingsState,
}));

vi.mock('@/app/store', () => ({
  useAppStore: Object.assign(
    (selector: (state: typeof mocks.storeState) => unknown) => selector(mocks.storeState),
    { getState: () => mocks.storeState },
  ),
}));

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    takePendingDeepLink: (...args: unknown[]) => mocks.takePendingDeepLink(...args),
  },
}));

describe('useDeepLinkListener', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mocks.settingsState = { settings: undefined, isLoading: true };
    mocks.storeState.activeGameId = null;
  });

  it('defers takePendingDeepLink until settings and activeGameId hydrate', async () => {
    mocks.takePendingDeepLink.mockResolvedValue({
      kind: 'open_discover_mod',
      mod_id: 999,
      file_id: null,
      game_hint: 'gimi',
    });

    const { rerender } = renderHook(() => useDeepLinkListener());
    expect(mocks.takePendingDeepLink).not.toHaveBeenCalled();

    mocks.settingsState = {
      settings: { games: [{ id: 'g1', name: 'Genshin', game_type: 0 }] },
      isLoading: false,
    };
    mocks.storeState.activeGameId = 'g1';
    rerender();

    await waitFor(() => expect(mocks.takePendingDeepLink).toHaveBeenCalledOnce());
    await waitFor(() =>
      expect(mocks.storeState.openDiscoverModTarget).toHaveBeenCalledWith(999, null, 'gimi'),
    );
  });
});
