import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { AppSettings, ColdStorageOverviewDto } from '@/shared/api/tauri/bindings.gen';
import { ColdStoragePanel } from './ColdStoragePanel';

vi.unmock('@tanstack/react-query');

const mockGetOverview = vi.fn();
const mockCompressMods = vi.fn();
const mockRestoreMod = vi.fn();
const mockSweepNow = vi.fn();
const mockSaveSettingsAsync = vi.fn();
const mockClearProgress = vi.fn();
const mockPublishQueryScopes = vi.fn().mockResolvedValue(undefined);
const mockToastSuccess = vi.fn();
const mockToastInfo = vi.fn();
const mockToastWarning = vi.fn();
const mockToastError = vi.fn();

const progressState: {
  current: {
    gameId: string;
    current: number;
    total: number;
    modName: string;
    phase: string;
  } | null;
} = { current: null };

const settingsState: { current: AppSettings } = {
  current: {
    language: 'en',
    theme: 'dark',
    setup_completed: true,
    active_game: 'game-1',
    safety: {
      enabled: true,
      pin_hash: null,
      pin_salt: null,
      recovery_hint: null,
      runtime_safe_mode_by_game: { 'game-1': false },
      nsfw_keywords: [],
      auto_hide_nsfw: false,
      blur_nsfw: false,
      confirm_actions: true,
    },
    ai: {
      enabled: false,
      provider: 'gemini',
      api_key: null,
      model: 'gemini-2.0-flash',
    },
    auto_close_launcher: false,
    cold_storage: {
      enabled: false,
      idle_days: 30,
      auto_sweep_minutes: 60,
    },
  } as unknown as AppSettings,
};

const sampleOverview: ColdStorageOverviewDto = {
  candidates: [
    {
      modId: 'cand-safe',
      modName: 'Safe Idle Mod',
      folderPath: 'D:/Mods/Char/DISABLED Safe Idle Mod',
      relativePath: 'Char/DISABLED Safe Idle Mod',
      isSafe: true,
      sizeBytes: 10_485_760,
      disabledAt: '2026-11-01T00:00:00Z',
      idleDays: 45,
    },
    {
      modId: 'cand-unsafe',
      modName: 'Hidden Unsafe Candidate',
      folderPath: 'D:/Mods/Char/DISABLED Hidden Unsafe Candidate',
      relativePath: 'Char/DISABLED Hidden Unsafe Candidate',
      isSafe: false,
      sizeBytes: 5_242_880,
      disabledAt: '2026-11-02T00:00:00Z',
      idleDays: 40,
    },
  ],
  archives: [
    {
      modId: 'arch-safe',
      gameId: 'game-1',
      modName: 'Archived Safe Mod',
      originalRelPath: 'Char/DISABLED Archived Safe Mod',
      archiveRelPath: '.emmm-cold/arch-safe.emcs',
      isSafe: true,
      originalBytes: 20_971_520,
      compressedBytes: 10_485_760,
      fileCount: 12,
      storageState: 'cold',
      archivedAt: '2026-11-10T00:00:00Z',
    },
    {
      modId: 'arch-unsafe',
      gameId: 'game-1',
      modName: 'Hidden Unsafe Archive',
      originalRelPath: 'Char/DISABLED Hidden Unsafe Archive',
      archiveRelPath: '.emmm-cold/arch-unsafe.emcs',
      isSafe: false,
      originalBytes: 4_194_304,
      compressedBytes: 2_097_152,
      fileCount: 4,
      storageState: 'cold',
      archivedAt: '2026-11-11T00:00:00Z',
    },
  ],
  totalCandidateBytes: 15_728_640,
  totalOriginalBytes: 25_165_824,
  totalCompressedBytes: 12_582_912,
  totalReclaimedBytes: 12_582_912,
};

vi.mock('@/entities/settings', () => ({
  useSettings: () => ({
    settings: settingsState.current,
    saveSettingsAsync: mockSaveSettingsAsync,
  }),
}));

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    coldStorageGetOverview: (...args: unknown[]) => mockGetOverview(...args),
    coldStorageCompressMods: (...args: unknown[]) => mockCompressMods(...args),
    coldStorageRestoreMod: (...args: unknown[]) => mockRestoreMod(...args),
    coldStorageSweepNow: (...args: unknown[]) => mockSweepNow(...args),
  },
}));

vi.mock('../hooks/useColdStorageProgress', () => ({
  useColdStorageProgress: () => ({
    progress: progressState.current,
    clearProgress: mockClearProgress,
  }),
}));

vi.mock('@tanstack/react-virtual', () => ({
  useVirtualizer: ({ count }: { count: number }) => ({
    getTotalSize: () => count * 54,
    getVirtualItems: () =>
      Array.from({ length: count }, (_, index) => ({
        index,
        key: index,
        size: 54,
        start: index * 54,
      })),
  }),
}));

vi.mock('@/shared/ui/toast', () => ({
  toast: {
    success: (...args: unknown[]) => mockToastSuccess(...args),
    info: (...args: unknown[]) => mockToastInfo(...args),
    warning: (...args: unknown[]) => mockToastWarning(...args),
    error: (...args: unknown[]) => mockToastError(...args),
  },
}));

vi.mock('@/shared/lib/queryRefresh', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/shared/lib/queryRefresh')>();
  return {
    ...actual,
    publishQueryScopes: (...args: unknown[]) => mockPublishQueryScopes(...args),
  };
});

vi.mock('react-i18next', async (importOriginal) => ({
  ...(await importOriginal<typeof import('react-i18next')>()),
  useTranslation: () => ({
    t: (key: string, opts?: Record<string, unknown>) =>
      opts ? `${key}:${JSON.stringify(opts)}` : key,
  }),
}));

function renderPanel() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return render(
    <QueryClientProvider client={client}>
      <ColdStoragePanel gameId="game-1" />
    </QueryClientProvider>,
  );
}

describe('ColdStoragePanel', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    progressState.current = null;
    settingsState.current = {
      ...settingsState.current,
      safety: {
        ...settingsState.current.safety,
        runtime_safe_mode_by_game: { 'game-1': false },
      },
      cold_storage: {
        enabled: false,
        idle_days: 30,
        auto_sweep_minutes: 60,
      },
    };
    mockGetOverview.mockResolvedValue(sampleOverview);
    mockCompressMods.mockResolvedValue({
      processed: 1,
      failed: 0,
      reclaimedBytes: 5_000_000,
      errors: [],
    });
    mockRestoreMod.mockResolvedValue('Char/DISABLED Archived Safe Mod');
    mockSweepNow.mockResolvedValue({
      processed: 1,
      failed: 0,
      reclaimedBytes: 5_000_000,
      errors: [],
    });
    mockSaveSettingsAsync.mockResolvedValue(undefined);
  });

  it('filters unsafe candidates and archives when Safe Mode is enabled', async () => {
    settingsState.current = {
      ...settingsState.current,
      safety: {
        ...settingsState.current.safety,
        runtime_safe_mode_by_game: { 'game-1': true },
      },
    };

    renderPanel();

    expect(await screen.findByText('Safe Idle Mod')).toBeInTheDocument();
    expect(screen.queryByText('Hidden Unsafe Candidate')).not.toBeInTheDocument();
    expect(screen.getByText(/cold_storage\.safe_mode_hidden.*count":2/)).toBeInTheDocument();

    fireEvent.click(screen.getByRole('tab', { name: /Archived/i }));
    expect(screen.getByText('Archived Safe Mod')).toBeInTheDocument();
    expect(screen.queryByText('Hidden Unsafe Archive')).not.toBeInTheDocument();
  });

  it('selects idle candidates and triggers compression', async () => {
    renderPanel();

    const safeItem = await screen.findByText('Safe Idle Mod');
    const rowCheckbox = safeItem.closest('label')?.querySelector('input[type="checkbox"]');
    expect(rowCheckbox).toBeTruthy();
    fireEvent.click(rowCheckbox!);

    const archiveButton = screen.getByRole('button', {
      name: /cold_storage\.compress_selected.*count":1/,
    });
    fireEvent.click(archiveButton);

    await waitFor(() => {
      expect(mockCompressMods).toHaveBeenCalledWith('game-1', ['cand-safe'], 'zstd');
    });
    expect(mockClearProgress).toHaveBeenCalled();
    expect(mockToastSuccess).toHaveBeenCalled();
  });

  it('supports restore and restore-and-enable actions on cold archives', async () => {
    renderPanel();

    await screen.findByText('Safe Idle Mod');
    fireEvent.click(screen.getByRole('tab', { name: /Archived/i }));
    await screen.findByText('Archived Safe Mod');
    const restoreButtons = screen.getAllByRole('button', {
      name: /scanner:cold_storage\.restore$/,
    });
    fireEvent.click(restoreButtons[0]);

    await waitFor(() => {
      expect(mockRestoreMod).toHaveBeenCalledWith('game-1', 'arch-safe', false);
    });

    const restoreEnableButtons = screen.getAllByRole('button', {
      name: /scanner:cold_storage\.restore_enable/,
    });
    fireEvent.click(restoreEnableButtons[0]);

    await waitFor(() => {
      expect(mockRestoreMod).toHaveBeenCalledWith('game-1', 'arch-safe', true);
    });
  });

  it('persists auto-sweep config inside Settings menu', async () => {
    renderPanel();
    await screen.findByText('Safe Idle Mod');

    const toggle = screen.getByRole('checkbox', {
      name: /scanner:cold_storage\.auto_sweep/,
    });
    fireEvent.click(toggle);

    await waitFor(() => {
      expect(mockSaveSettingsAsync).toHaveBeenCalledWith(
        expect.objectContaining({
          cold_storage: {
            enabled: true,
            idle_days: 30,
            auto_sweep_minutes: 60,
          },
        }),
      );
    });
  });

  it('displays live compression progress with modName', async () => {
    let resolveCompress!: (value: {
      processed: number;
      failed: number;
      reclaimedBytes: number;
      errors: string[];
    }) => void;
    mockCompressMods.mockImplementation(
      () =>
        new Promise((resolve) => {
          resolveCompress = resolve;
        }),
    );
    progressState.current = {
      gameId: 'game-1',
      current: 1,
      total: 3,
      modName: 'Safe Idle Mod',
      phase: 'compressing',
    };

    renderPanel();
    const safeItem = await screen.findByText('Safe Idle Mod');
    fireEvent.click(safeItem.closest('label')!.querySelector('input[type="checkbox"]')!);
    fireEvent.click(
      screen.getByRole('button', {
        name: /cold_storage\.compress_selected.*count":1/,
      }),
    );

    expect(await screen.findByText('1 / 3')).toBeInTheDocument();
    expect(screen.getByText(/scanner:cold_storage\.progress_label/)).toBeInTheDocument();
    expect(screen.getAllByText(/Safe Idle Mod/).length).toBeGreaterThanOrEqual(2);

    resolveCompress({ processed: 1, failed: 0, reclaimedBytes: 5_000_000, errors: [] });
  });

  it('publishes workspace query scopes on compress/restore and shows toast when settings save rejects', async () => {
    mockSaveSettingsAsync.mockRejectedValueOnce(new Error('disk readonly'));
    renderPanel();
    const safeItem = await screen.findByText('Safe Idle Mod');

    const toggle = screen.getByRole('checkbox', {
      name: /scanner:cold_storage\.auto_sweep/,
    });
    fireEvent.click(toggle);

    await waitFor(() => {
      expect(mockToastError).toHaveBeenCalledWith(
        expect.stringContaining('settings:maintenance.cold_storage_save_failed'),
      );
    });

    fireEvent.click(safeItem.closest('label')!.querySelector('input[type="checkbox"]')!);
    fireEvent.click(
      screen.getByRole('button', {
        name: /cold_storage\.compress_selected.*count":1/,
      }),
    );
    await waitFor(() => {
      expect(mockPublishQueryScopes).toHaveBeenCalledWith(
        expect.anything(),
        [
          'workspaceViewModel',
          'folderStructure',
          'objectRows',
          'objectCounts',
          'dashboard',
          'collectionRuntime',
        ],
        'active',
      );
    });

    mockPublishQueryScopes.mockClear();
    fireEvent.click(screen.getByRole('tab', { name: /Archived/i }));
    fireEvent.click(screen.getAllByRole('button', { name: 'scanner:cold_storage.restore' })[0]);
    await waitFor(() => {
      expect(mockPublishQueryScopes).toHaveBeenCalledWith(
        expect.anything(),
        [
          'workspaceViewModel',
          'folderStructure',
          'objectRows',
          'objectCounts',
          'dashboard',
          'collectionRuntime',
        ],
        'active',
      );
    });
  });

  it('filters candidates by minimum size and passes selected compression preset', async () => {
    renderPanel();

    await screen.findByText('Safe Idle Mod');

    fireEvent.change(screen.getByLabelText('scanner:cold_storage.min_size_label'), {
      target: { value: '250' },
    });
    expect(screen.queryByText('Safe Idle Mod')).toBeNull();

    fireEvent.change(screen.getByLabelText('scanner:cold_storage.min_size_label'), {
      target: { value: '0' },
    });
    const safeItem = await screen.findByText('Safe Idle Mod');
    fireEvent.click(safeItem.closest('label')!.querySelector('input[type="checkbox"]')!);

    fireEvent.change(screen.getByLabelText('scanner:cold_storage.preset_label'), {
      target: { value: 'max' },
    });
    fireEvent.click(
      screen.getByRole('button', {
        name: /cold_storage\.compress_selected.*count":1/,
      }),
    );

    await waitFor(() => {
      expect(mockCompressMods).toHaveBeenCalledWith('game-1', ['cand-safe'], 'max');
    });
  });

  it('triggers coldStorageSweepNow from Settings menu and refreshes overview', async () => {
    renderPanel();
    await screen.findByText('Safe Idle Mod');

    const initialOverviewCalls = mockGetOverview.mock.calls.length;
    fireEvent.click(screen.getByRole('button', { name: /scanner:cold_storage\.sweep_now/ }));

    await waitFor(() => {
      expect(mockSweepNow).toHaveBeenCalledWith('game-1');
    });
    expect(mockToastSuccess).toHaveBeenCalled();
    await waitFor(() => {
      expect(mockGetOverview.mock.calls.length).toBeGreaterThan(initialOverviewCalls);
    });
  });

  it('shows info toast when sweep processes 0 mods with 0 failures', async () => {
    mockSweepNow.mockResolvedValueOnce({
      processed: 0,
      failed: 0,
      reclaimedBytes: 0,
      errors: [],
    });
    renderPanel();
    await screen.findByText('Safe Idle Mod');

    fireEvent.click(screen.getByRole('button', { name: /scanner:cold_storage\.sweep_now/ }));

    await waitFor(() => {
      expect(mockToastInfo).toHaveBeenCalledWith('scanner:cold_storage.no_candidates');
    });
    expect(mockToastSuccess).not.toHaveBeenCalled();
  });

  it('computes summary bytes from filtered candidates and prunes selectedIds when Safe Mode toggles on', async () => {
    const client = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });
    const { rerender } = render(
      <QueryClientProvider client={client}>
        <ColdStoragePanel gameId="game-1" />
      </QueryClientProvider>,
    );

    const unsafeItem = await screen.findByText('Hidden Unsafe Candidate');
    expect(screen.getByText('2 (15 MB)')).toBeInTheDocument();

    fireEvent.click(unsafeItem.closest('label')!.querySelector('input[type="checkbox"]')!);
    expect(
      screen.getByRole('button', {
        name: /cold_storage\.compress_selected.*count":1/,
      }),
    ).toBeEnabled();

    settingsState.current = {
      ...settingsState.current,
      safety: {
        ...settingsState.current.safety,
        runtime_safe_mode_by_game: { 'game-1': true },
      },
    };
    rerender(
      <QueryClientProvider client={client}>
        <ColdStoragePanel gameId="game-1" />
      </QueryClientProvider>,
    );

    expect(await screen.findByText('1 (10 MB)')).toBeInTheDocument();
    expect(
      screen.getByRole('button', {
        name: /cold_storage\.compress_selected.*count":0/,
      }),
    ).toBeDisabled();
  });
});
