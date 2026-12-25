import { createElement, type ReactNode } from 'react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { act, renderHook, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { useSettings } from '@/entities/settings';
import type { AppSettings } from '@/shared/api/tauri/bindings.gen';
import { useToastStore } from '@/shared/ui/toast';

const mockCommands = vi.hoisted(() => ({
  getSettings: vi.fn(),
  saveSettings: vi.fn(),
  setTheme: vi.fn(),
  setLanguage: vi.fn(),
  setAiApiKey: vi.fn(),
  deleteAiApiKey: vi.fn(),
  setMod3dBaseAssetsConfig: vi.fn(),
  setTelemetryEnabled: vi.fn(),
  setDisplayComfort: vi.fn(),
  saveHotkeyConfiguration: vi.fn(),
  runMaintenance: vi.fn(),
}));

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: mockCommands,
}));

vi.mock('@/shared/i18n/config', () => ({
  changeAppLanguage: vi.fn().mockResolvedValue(undefined),
}));

function makeSettings(overrides: Partial<AppSettings> = {}): AppSettings {
  return {
    theme: 'light',
    language: 'en',
    games: [],
    active_game_id: null,
    safety: { keywords: [] },
    ai: { enabled: false, has_api_key: false, base_url: null },
    auto_close_launcher: false,
    ...overrides,
  } as AppSettings;
}

function createTestWrapper() {
  const queryClient = new QueryClient({
    defaultOptions: {
      queries: { retry: false },
      mutations: { retry: false },
    },
  });
  function Wrapper({ children }: { children: ReactNode }) {
    return createElement(QueryClientProvider, { client: queryClient }, children);
  }
  return { queryClient, Wrapper };
}

describe('useSettings', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    useToastStore.setState({ toasts: [] });
  });

  it('loads settings via typed commands.getSettings into React Query cache', async () => {
    mockCommands.getSettings.mockResolvedValue(makeSettings({ theme: 'dark', language: 'id' }));
    const { Wrapper } = createTestWrapper();

    const { result } = renderHook(() => useSettings(), { wrapper: Wrapper });
    await waitFor(() => expect(result.current.isLoading).toBe(false));

    expect(result.current.settings?.theme).toBe('dark');
    expect(result.current.settings?.language).toBe('id');
    expect(mockCommands.getSettings).toHaveBeenCalledTimes(1);
  });

  it('updates cached theme when updateTheme mutation succeeds', async () => {
    const initial = makeSettings({ theme: 'light' });
    const updated = makeSettings({ theme: 'dark' });
    mockCommands.getSettings.mockResolvedValue(initial);
    mockCommands.setTheme.mockResolvedValue(updated);
    const { queryClient, Wrapper } = createTestWrapper();

    const { result } = renderHook(() => useSettings(), { wrapper: Wrapper });
    await waitFor(() => expect(result.current.settings?.theme).toBe('light'));

    await act(async () => {
      await result.current.updateTheme.mutateAsync('dark');
    });

    expect(mockCommands.setTheme).toHaveBeenCalledWith('dark');
    expect(queryClient.getQueryData<AppSettings>(['settings'])?.theme).toBe('dark');
    expect(useToastStore.getState().toasts.some((t) => t.type === 'success')).toBe(true);
  });

  it('shows an error toast when saveSettings rejects', async () => {
    const initial = makeSettings({ theme: 'light' });
    mockCommands.getSettings.mockResolvedValue(initial);
    mockCommands.saveSettings.mockRejectedValue(new Error('disk full'));
    const { Wrapper } = createTestWrapper();

    const { result } = renderHook(() => useSettings(), { wrapper: Wrapper });
    await waitFor(() => expect(result.current.isLoading).toBe(false));

    await act(async () => {
      await expect(result.current.saveSettingsAsync(initial)).rejects.toThrow('disk full');
    });

    expect(useToastStore.getState().toasts.some((t) => t.type === 'error')).toBe(true);
  });
});
