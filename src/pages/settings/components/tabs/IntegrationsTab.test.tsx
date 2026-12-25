import { fireEvent, render, screen, waitFor } from '@/tests/testing/test-utils';
import { open as openDialog } from '@tauri-apps/plugin-dialog';
import { describe, beforeEach, expect, it, vi } from 'vitest';
import IntegrationsTab from './IntegrationsTab';

const mockBaseAssetsMutate = vi.fn();
const mockBaseAssetsMutateAsync = vi.fn();
const mockAddToast = vi.fn();
let configuredBaseAssetsDir: string | null = null;
let configuredAutoDownload = false;

vi.mock('@tauri-apps/plugin-dialog', () => ({
  open: vi.fn(),
}));

vi.mock('@/entities/settings', () => ({
  useSettings: () => ({
    settings: {
      active_game_id: 'game-gimi',
      games: [{ id: 'game-gimi' }],
      external_tools: {
        mod_3d_base_assets_dir: configuredBaseAssetsDir,
        mod_3d_auto_download_base_assets: configuredAutoDownload,
      },
    },
    setMod3dBaseAssetsConfig: {
      mutate: mockBaseAssetsMutate,
      mutateAsync: mockBaseAssetsMutateAsync,
      isPending: false,
    },
  }),
}));

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    checkConfiguredPathExistsCmd: vi.fn(),
    importMod3dFaceFromFrameDumpCmd: vi.fn(),
    getMod3dBaseAssetsCacheStatsCmd: vi.fn(),
    clearMod3dBaseAssetsCacheCmd: vi.fn(),
  },
}));

vi.mock('@/shared/ui/toast', () => ({
  useToastStore: (selector?: (state: { addToast: typeof mockAddToast }) => unknown) => {
    const state = { addToast: mockAddToast };
    return selector ? selector(state) : state;
  },
}));

describe('IntegrationsTab', () => {
  beforeEach(async () => {
    vi.clearAllMocks();
    configuredBaseAssetsDir = null;
    configuredAutoDownload = false;
    mockBaseAssetsMutateAsync.mockResolvedValue(undefined);
    const { commands } = await import('@/shared/api/tauri/bindings');
    vi.mocked(commands.checkConfiguredPathExistsCmd).mockResolvedValue(false);
    vi.mocked(commands.importMod3dFaceFromFrameDumpCmd).mockResolvedValue({
      character_name: 'Amber',
      imported_files: 2,
      source_dir: 'C:/FrameAnalysis-Amber',
    });
    vi.mocked(commands.getMod3dBaseAssetsCacheStatsCmd).mockResolvedValue({
      character_count: 1,
      file_count: 3,
      total_bytes: 2048,
    });
    vi.mocked(commands.clearMod3dBaseAssetsCacheCmd).mockResolvedValue(3);
  });

  it('lets the user configure a Base Assets folder and toggle on-demand download', async () => {
    vi.mocked(openDialog).mockResolvedValue('C:/Assets/BaseAssets');
    render(<IntegrationsTab />);

    expect(screen.getByTestId('base-assets-status')).toHaveTextContent('Not configured');

    fireEvent.click(screen.getByRole('button', { name: 'Select folder' }));
    await waitFor(() =>
      expect(mockBaseAssetsMutateAsync).toHaveBeenCalledWith({
        dir: 'C:/Assets/BaseAssets',
        autoDownload: false,
      }),
    );

    fireEvent.click(screen.getByRole('checkbox', { name: /Automatically fill missing faces/i }));
    expect(mockBaseAssetsMutate).toHaveBeenCalledWith({
      dir: null,
      autoDownload: true,
    });
  });

  it('imports Face assets from a selected FrameAnalysis or character folder', async () => {
    vi.mocked(openDialog).mockResolvedValue('C:/Dumps/Amber');
    const { commands } = await import('@/shared/api/tauri/bindings');
    render(<IntegrationsTab />);

    fireEvent.click(screen.getByRole('button', { name: /Import Face/i }));
    await waitFor(() =>
      expect(commands.importMod3dFaceFromFrameDumpCmd).toHaveBeenCalledWith(
        'game-gimi',
        'Amber',
        'C:/Dumps/Amber',
        null,
      ),
    );
  });

  it('displays Base Assets cache stats and clears the cache', async () => {
    const { commands } = await import('@/shared/api/tauri/bindings');
    render(<IntegrationsTab />);

    await waitFor(() =>
      expect(screen.getByTestId('base-assets-cache-summary')).toHaveTextContent(
        'Cache: 1 character(s) · 3 file(s) · 2 KB',
      ),
    );

    fireEvent.click(screen.getByRole('button', { name: /Clear cache/i }));
    await waitFor(() => expect(commands.clearMod3dBaseAssetsCacheCmd).toHaveBeenCalledOnce());
  });

  it('shows a missing configured Base Assets folder without clearing it', async () => {
    configuredBaseAssetsDir = 'C:/Missing/Assets';
    const { commands } = await import('@/shared/api/tauri/bindings');
    vi.mocked(commands.checkConfiguredPathExistsCmd).mockResolvedValue(false);

    render(<IntegrationsTab />);

    await waitFor(() =>
      expect(screen.getByTestId('base-assets-status')).toHaveTextContent('Folder not found'),
    );
    expect(screen.getByTestId('base-assets-path')).toHaveTextContent('C:/Missing/Assets');
    expect(mockBaseAssetsMutate).not.toHaveBeenCalled();
  });
});
