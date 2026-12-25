import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type {
  AppSettings,
  DupInternalAssetGroup,
  TextureBatchPlan,
} from '@/shared/api/tauri/bindings.gen';
import { OptimizePanel } from './OptimizePanel';

vi.unmock('@tanstack/react-query');

const mockTexturePreview = vi.fn();
const mockTextureExecute = vi.fn();
const mockDupScanInternal = vi.fn();
const mockDupHardlink = vi.fn();
const mockPreviewOptimizePlan = vi.fn();
const mockDupPreviewIniDdsRefs = vi.fn();
const mockGetSpaceExplorer = vi.fn();
const mockDeleteMod = vi.fn();
const mockColdOverview = vi.fn();
const mockSetPreviewProgress = vi.fn();

const settingsState: { current: AppSettings } = {
  current: {
    safety: { runtime_safe_mode_by_game: { 'game-1': false } },
  } as unknown as AppSettings,
};

vi.mock('@/entities/settings', () => ({
  useSettings: () => ({ settings: settingsState.current }),
}));

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    textureToolsPreviewBatch: (...args: unknown[]) => mockTexturePreview(...args),
    textureToolsExecuteBatch: (...args: unknown[]) => mockTextureExecute(...args),
    textureToolsCancelBatch: vi.fn(),
    textureToolsRestoreBackups: vi.fn().mockResolvedValue(0),
    dupScanInternalAssets: (...args: unknown[]) => mockDupScanInternal(...args),
    dupHardlinkInternalAsset: (...args: unknown[]) => mockDupHardlink(...args),
    previewOptimizePlan: (...args: unknown[]) => mockPreviewOptimizePlan(...args),
    previewOptimizeRun: vi.fn(),
    previewOptimizeCancel: vi.fn(),
    dupPreviewIniDdsRefs: (...args: unknown[]) => mockDupPreviewIniDdsRefs(...args),
    storageGetSpaceExplorer: (...args: unknown[]) => mockGetSpaceExplorer(...args),
    storageSetNtfsCompression: vi.fn(),
    deleteMod: (...args: unknown[]) => mockDeleteMod(...args),
    openInExplorer: vi.fn(),
    coldStorageGetOverview: (...args: unknown[]) => mockColdOverview(...args),
  },
}));

vi.mock('@/shared/lib/hooks/usePreviewOptimizerProgress', () => ({
  buildPreviewOptimizeConfig: (cfg: Record<string, unknown>) => cfg,
  usePreviewOptimizerProgress: () => ({ progress: null, setProgress: mockSetPreviewProgress }),
}));

vi.mock('@/shared/lib/queryRefresh', () => ({
  publishQueryInvalidations: vi.fn().mockResolvedValue(undefined),
  publishQueryScopes: vi.fn().mockResolvedValue(undefined),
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
    t: (key: string, opts?: string | Record<string, unknown>) => {
      if (typeof opts === 'string') return opts;
      if (typeof opts?.defaultValue === 'string') {
        return opts.defaultValue.replace(/\{\{(\w+)\}\}/g, (_, k: string) => String(opts[k] ?? ''));
      }
      return opts ? `${key}:${JSON.stringify(opts)}` : key;
    },
  }),
}));

function renderPanel() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={client}>
      <OptimizePanel gameId="game-1" modPath="D:/Mods" />
    </QueryClientProvider>,
  );
}

describe('OptimizePanel (v2 checklist)', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockColdOverview.mockResolvedValue({
      candidates: [],
      archives: [],
      totalCandidateBytes: 0,
      totalOriginalBytes: 0,
      totalCompressedBytes: 0,
      totalReclaimedBytes: 2 * 1024 * 1024 * 1024,
    });
  });

  it('scans textures individually and opens detail modal to resize', async () => {
    const preview: TextureBatchPlan = {
      total_found: 2,
      total_bytes_before: 10_000_000,
      entries: [
        {
          path: 'D:/Mods/A/body.dds',
          file_size_bytes: 6_000_000,
          width: 4096,
          height: 4096,
          target_width: 2048,
          target_height: 2048,
          skip_reason: null,
          linear_warning: false,
        } as never,
        {
          path: 'D:/Mods/A/normal.dds',
          file_size_bytes: 4_000_000,
          width: 4096,
          height: 4096,
          target_width: 2048,
          target_height: 2048,
          skip_reason: null,
          linear_warning: true,
        } as never,
      ],
    } as unknown as TextureBatchPlan;
    mockTexturePreview.mockResolvedValue(preview);
    mockTextureExecute.mockResolvedValue({
      completed: 1,
      skipped: 1,
      failed: 0,
      cancelled: false,
    });

    renderPanel();

    const scanButtons = screen.getAllByRole('button', { name: 'Scan' });
    fireEvent.click(scanButtons[0]);

    await waitFor(() => {
      expect(mockTexturePreview).toHaveBeenCalledWith('game-1', 'D:/Mods', 2048);
    });
    expect(await screen.findByRole('button', { name: 'Review' })).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Review' }));
    expect(await screen.findByRole('button', { name: /Resize 1 textures/i })).toBeInTheDocument();
  });

  it('does not render Check Larger Mods / Storage breakdown inside Optimize tab', () => {
    renderPanel();
    expect(screen.queryByText('Storage breakdown')).not.toBeInTheDocument();
    expect(screen.queryByText('Check Larger Mods')).not.toBeInTheDocument();
  });

  it('shows Safe badge when internal assets scan returns clean', async () => {
    const emptyGroups: DupInternalAssetGroup[] = [];
    mockDupScanInternal.mockResolvedValue(emptyGroups);

    renderPanel();

    const scanButtons = screen.getAllByRole('button', { name: 'Scan' });
    fireEvent.click(scanButtons[1]);

    expect(await screen.findByText('Safe')).toBeInTheDocument();
  });
});
