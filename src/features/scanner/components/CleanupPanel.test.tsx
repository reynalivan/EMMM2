import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { AppSettings, SpaceExplorerReportDto } from '@/shared/api/tauri/bindings.gen';
import { CleanupPanel } from './CleanupPanel';

vi.unmock('@tanstack/react-query');

const mockGetSpaceExplorer = vi.fn();
const mockScanJunkOrphans = vi.fn();
const mockInspectBackups = vi.fn();
const mockScanEmptyModFolders = vi.fn();
const mockListFrameDumps = vi.fn();
const mockDeleteMod = vi.fn();
const mockArchiveMod = vi.fn();
const mockColdOverview = vi.fn();
const mockAddToast = vi.fn();

const settingsState: { current: AppSettings } = {
  current: {
    safety: { runtime_safe_mode_by_game: { 'game-1': false } },
  } as unknown as AppSettings,
};

vi.mock('@/entities/settings', () => ({
  useSettings: () => ({ settings: settingsState.current }),
}));

vi.mock('@/shared/ui/toast', () => ({
  toast: { success: vi.fn(), error: vi.fn(), info: vi.fn() },
  useToastStore: (selector: (state: { addToast: typeof mockAddToast }) => unknown) =>
    selector({ addToast: mockAddToast }),
}));

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    storageScanJunkOrphans: (...args: unknown[]) => mockScanJunkOrphans(...args),
    storageTrashJunkOrphans: vi.fn(),
    textureToolsInspectBackups: (...args: unknown[]) => mockInspectBackups(...args),
    textureToolsDeleteBackups: vi.fn(),
    scanEmptyModFolders: (...args: unknown[]) => mockScanEmptyModFolders(...args),
    cleanEmptyModFolders: vi.fn(),
    listFrameDumps: (...args: unknown[]) => mockListFrameDumps(...args),
    deleteFrameDumps: vi.fn(),
    purgeOrphanedUserIniVarsCmd: vi.fn().mockResolvedValue(2),
    storageGetSpaceExplorer: (...args: unknown[]) => mockGetSpaceExplorer(...args),
    storageSetNtfsCompression: vi.fn(),
    deleteMod: (...args: unknown[]) => mockDeleteMod(...args),
    openInExplorer: vi.fn(),
    coldStorageGetOverview: (...args: unknown[]) => mockColdOverview(...args),
    coldStorageCompressMods: (...args: unknown[]) => mockArchiveMod(...args),
  },
}));

vi.mock('@tanstack/react-virtual', () => ({
  useVirtualizer: ({ count }: { count: number }) => ({
    getTotalSize: () => count * 58,
    getVirtualItems: () =>
      Array.from({ length: count }, (_, index) => ({
        index,
        key: index,
        size: 58,
        start: index * 58,
      })),
  }),
}));

vi.mock('react-i18next', async (importOriginal) => ({
  ...(await importOriginal<typeof import('react-i18next')>()),
  useTranslation: () => ({
    t: (key: string, defaultValueOrOpts?: string | Record<string, unknown>) => {
      if (typeof defaultValueOrOpts === 'string') return defaultValueOrOpts;
      if (typeof defaultValueOrOpts?.defaultValue === 'string') {
        return defaultValueOrOpts.defaultValue.replace(/\{\{(\w+)\}\}/g, (_, k: string) =>
          String(defaultValueOrOpts[k] ?? ''),
        );
      }
      return key;
    },
  }),
}));

function renderPanel() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={client}>
      <CleanupPanel gameId="game-1" modPath="D:/Mods" />
    </QueryClientProvider>,
  );
}

describe('CleanupPanel (Check Larger Mods + DiskTree + Sorted List + Archive)', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    settingsState.current = {
      safety: { runtime_safe_mode_by_game: { 'game-1': false } },
    } as unknown as AppSettings;
    mockScanJunkOrphans.mockResolvedValue({ items: [] });
    mockInspectBackups.mockResolvedValue({ file_count: 0, total_bytes: 0 });
    mockScanEmptyModFolders.mockResolvedValue([]);
    mockListFrameDumps.mockResolvedValue([]);
    mockColdOverview.mockResolvedValue({
      candidates: [],
      archives: [],
      totalCandidateBytes: 0,
      totalOriginalBytes: 0,
      totalCompressedBytes: 0,
      totalReclaimedBytes: 2 * 1024 * 1024 * 1024,
    });
  });

  it('shows DiskTree and size-sorted List together with Archive and Delete actions', async () => {
    const report: SpaceExplorerReportDto = {
      totalBytes: 5 * 1024 * 1024 * 1024,
      hiddenUnsafeCount: 0,
      categories: {
        ddsBytes: 4 * 1024 * 1024 * 1024,
        bufBytes: 1024 * 1024 * 1024,
        previewBytes: 0,
        backupJunkBytes: 0,
        archiveBytes: 0,
        otherBytes: 0,
      },
      mods: [
        {
          modId: 'm2',
          modName: 'Amber Summer',
          folderPath: 'D:/Mods/Amber/Amber Summer',
          relativePath: 'Amber/Amber Summer',
          isEnabled: true,
          isSafe: true,
          totalBytes: 512 * 1024 * 1024,
          ddsBytes: 400 * 1024 * 1024,
          bufBytes: 112 * 1024 * 1024,
          junkBytes: 0,
        },
        {
          modId: 'm1',
          modName: 'Old Disabled Mod',
          folderPath: 'D:/Mods/Amber/DISABLED Old Disabled Mod',
          relativePath: 'Amber/DISABLED Old Disabled Mod',
          isEnabled: false,
          isSafe: true,
          totalBytes: 1024 * 1024 * 1024,
          ddsBytes: 900 * 1024 * 1024,
          bufBytes: 124 * 1024 * 1024,
          junkBytes: 0,
        },
      ],
    };
    mockGetSpaceExplorer.mockResolvedValue(report);
    mockDeleteMod.mockResolvedValue({ trashed: true });
    mockArchiveMod.mockResolvedValue({
      processed: 1,
      failed: 0,
      reclaimedBytes: 600 * 1024 * 1024,
      errors: [],
    });

    renderPanel();

    const scanButtons = screen.getAllByRole('button', { name: 'Scan' });
    fireEvent.click(scanButtons[scanButtons.length - 1]);

    await waitFor(() => expect(mockGetSpaceExplorer).toHaveBeenCalledWith('game-1'));
    fireEvent.click(await screen.findByRole('button', { name: 'Review' }));

    // Both DiskTree group AND sorted List render together
    expect(await screen.findByRole('button', { name: /Amber, 2 mods/i })).toBeInTheDocument();
    expect(screen.getByText('Largest mods (sorted by size)')).toBeInTheDocument();
    expect(screen.getAllByText('Amber Summer').length).toBeGreaterThanOrEqual(2);

    // Archive disabled mod directly to Cold Storage
    fireEvent.click(screen.getByRole('button', { name: /Archive/i }));
    await waitFor(() => {
      expect(mockArchiveMod).toHaveBeenCalledWith('game-1', ['m1'], 'zstd');
    });
  });

  it('skips backup scan in Start Scan when Safe Mode is active and tracks parallel busy states', async () => {
    settingsState.current = {
      safety: { runtime_safe_mode_by_game: { 'game-1': true } },
    } as unknown as AppSettings;
    let resolveJunk!: (val: { items: [] }) => void;
    let resolveEmpty!: (val: []) => void;
    mockScanJunkOrphans.mockReturnValue(
      new Promise((resolve) => {
        resolveJunk = resolve;
      }),
    );
    mockScanEmptyModFolders.mockReturnValue(
      new Promise((resolve) => {
        resolveEmpty = resolve;
      }),
    );
    mockGetSpaceExplorer.mockResolvedValue({
      totalBytes: 0,
      hiddenUnsafeCount: 0,
      categories: {
        ddsBytes: 0,
        bufBytes: 0,
        previewBytes: 0,
        backupJunkBytes: 0,
        archiveBytes: 0,
        otherBytes: 0,
      },
      mods: [],
    });

    renderPanel();
    fireEvent.click(screen.getByRole('button', { name: 'Start Scan' }));

    await waitFor(() => {
      expect(screen.getAllByText('Checking...')).toHaveLength(2);
    });
    expect(mockInspectBackups).not.toHaveBeenCalled();

    resolveJunk({ items: [] });
    await waitFor(() => {
      expect(screen.getAllByText('Checking...')).toHaveLength(1);
    });

    resolveEmpty([]);
    await waitFor(() => {
      expect(screen.queryByText('Checking...')).not.toBeInTheDocument();
    });
  });

  it('discards stale scan results after switching gameId', async () => {
    let resolveOldScan!: (val: {
      items: Array<{ path: string; relPath: string; sizeBytes: number; kind: 'junk' }>;
    }) => void;
    mockScanJunkOrphans.mockReturnValueOnce(
      new Promise((resolve) => {
        resolveOldScan = resolve;
      }),
    );

    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    const { rerender } = render(
      <QueryClientProvider client={client}>
        <CleanupPanel gameId="game-1" modPath="D:/Mods" />
      </QueryClientProvider>,
    );

    const scanButtons = screen.getAllByRole('button', { name: 'Scan' });
    fireEvent.click(scanButtons[0]);

    rerender(
      <QueryClientProvider client={client}>
        <CleanupPanel gameId="game-2" modPath="D:/Mods2" />
      </QueryClientProvider>,
    );

    resolveOldScan({
      items: [{ path: 'D:/Mods/old.bak', relPath: 'old.bak', sizeBytes: 1024, kind: 'junk' }],
    });

    await waitFor(() => {
      expect(screen.queryByText(/1 files/)).not.toBeInTheDocument();
    });
  });
});
