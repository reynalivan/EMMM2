import { describe, expect, it, vi, beforeEach } from 'vitest';
import { fireEvent, render, screen, waitFor } from '../../../tests/testing/test-utils';
import GroupComparisonModal from './GroupComparisonModal';
import { IgnoredPairsModal } from './IgnoredPairsModal';
import { InternalAssetsPanel } from './InternalAssetsPanel';
import * as hooks from '../hooks/useDedup';
import { commands } from '@/shared/api/tauri/bindings';

const mockUseSettings = vi.fn(() => ({ settings: undefined as unknown }));
vi.mock('@/entities/settings', () => ({
  useSettings: () => mockUseSettings(),
}));

vi.mock('../hooks/useDedup', () => ({
  useInspectDuplicateGroup: vi.fn(),
  useIgnoredPairs: vi.fn(),
  useRemoveIgnoredPair: vi.fn(),
  useRecoverAllIgnoredPairs: vi.fn(),
  useInternalAssetDuplicates: vi.fn(),
  useHardlinkInternalAsset: vi.fn(),
}));

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    dupHardlinkInternalAsset: vi.fn(),
  },
}));

describe('Scanner modal and internal asset panels', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockUseSettings.mockReturnValue({ settings: undefined });
  });

  it('renders MovedOrRenamed diffs, notes, fileCount, and modifiedAt in GroupComparisonModal', () => {
    vi.mocked(hooks.useInspectDuplicateGroup).mockReturnValue({
      isLoading: false,
      error: null,
      data: {
        groupId: 'grp-1',
        confidenceScore: 88,
        canHardlink: false,
        hardlinkBlockReason: 'Different files',
        sharedExactBytes: 4096,
        members: [
          {
            folderPath: 'C:/Mods/Alpha',
            displayName: 'Alpha Mod',
            isEnabled: true,
            collectionNames: [],
            totalSizeBytes: 8192,
            fileCount: 3,
            modifiedAt: Math.floor(Date.now() / 1000) - 60,
          },
        ],
        files: [
          {
            relPath: 'textures/body.dds',
            status: 'movedOrRenamed',
            memberSizes: [4096],
            note: 'Matched across paths: alt/body_v2.dds',
          },
        ],
      },
    } as never);

    render(<GroupComparisonModal isOpen gameId="genshin" groupId="grp-1" onClose={vi.fn()} />);

    expect(screen.getByText('3 files')).toBeInTheDocument();
    expect(screen.getByText('Renamed')).toBeInTheDocument();
    expect(screen.getByText('Matched across paths: alt/body_v2.dds')).toBeInTheDocument();
    expect(screen.getByText('1m ago')).toBeInTheDocument();
  });

  it('filters ignored pairs, shows relative paths, and invokes Recover All', () => {
    const recoverAllMutate = vi.fn();
    vi.mocked(hooks.useIgnoredPairs).mockReturnValue({
      isLoading: false,
      data: [
        {
          id: 'pair-1',
          folderAId: 'Alice/Blue',
          folderBId: 'Alice/BlueCopy',
          folderAName: 'Blue Original',
          folderBName: 'Blue Copy',
          reason: 'Exact Match',
          ignoredAt: '2026-01-01T00:00:00Z',
        },
        {
          id: 'pair-2',
          folderAId: 'Bob/Red',
          folderBId: 'Bob/RedAlt',
          folderAName: 'Red Original',
          folderBName: 'Red Alt',
          reason: 'Name Match',
          ignoredAt: '2026-01-02T00:00:00Z',
        },
      ],
    } as never);
    vi.mocked(hooks.useRemoveIgnoredPair).mockReturnValue({
      mutate: vi.fn(),
      isPending: false,
    } as never);
    vi.mocked(hooks.useRecoverAllIgnoredPairs).mockReturnValue({
      mutate: recoverAllMutate,
      isPending: false,
    } as never);

    render(<IgnoredPairsModal gameId="genshin" onClose={vi.fn()} />);

    expect(screen.getByText('Blue Original').closest('td')).toHaveAttribute('title', 'Alice/Blue');
    fireEvent.change(screen.getByPlaceholderText(/Search ignored mods or paths/i), {
      target: { value: 'Bob/Red' },
    });
    expect(screen.queryByText('Blue Original')).toBeNull();
    expect(screen.getByText('Red Original')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: /Recover All \(2\)/i }));
    expect(recoverAllMutate).toHaveBeenCalledWith(['pair-1', 'pair-2']);
  });

  it('filters unsafe internal asset groups under Safe Mode and hardlinks copies', async () => {
    const singleHardlink = vi.fn();
    const refetch = vi.fn().mockResolvedValue(undefined);
    mockUseSettings.mockReturnValue({
      settings: { safety: { runtime_safe_mode_by_game: { genshin: true } } },
    });
    vi.mocked(commands.dupHardlinkInternalAsset).mockResolvedValue({
      status: 'ok',
      data: 1,
    } as never);
    vi.mocked(hooks.useHardlinkInternalAsset).mockReturnValue({
      mutate: singleHardlink,
      isPending: false,
    } as never);
    vi.mocked(hooks.useInternalAssetDuplicates).mockReturnValue({
      isLoading: false,
      isFetching: false,
      error: null,
      refetch,
      data: [
        {
          groupId: 'int-safe',
          modId: 'mod-1',
          modDisplayName: 'Safe Suit',
          modFolderPath: 'SafeSuit',
          isSafe: true,
          fileSizeBytes: 4_000_000,
          wastedBytes: 4_000_000,
          keeperPath: 'v1/tex.dds',
          duplicatePaths: ['v2/tex.dds'],
          canHardlink: true,
          hardlinkBlockReason: null,
        },
        {
          groupId: 'int-unsafe',
          modId: 'mod-2',
          modDisplayName: 'Unsafe Suit',
          modFolderPath: 'UnsafeSuit',
          isSafe: false,
          fileSizeBytes: 5_000_000,
          wastedBytes: 5_000_000,
          keeperPath: 'v1/a.dds',
          duplicatePaths: ['v2/a.dds'],
          canHardlink: true,
          hardlinkBlockReason: null,
        },
      ],
    } as never);

    render(<InternalAssetsPanel gameId="genshin" />);

    expect(screen.getByText(/1 unsafe mod group\(s\) hidden by Safe Mode/i)).toBeInTheDocument();
    expect(screen.getByText('Safe Suit')).toBeInTheDocument();
    expect(screen.queryByText('Unsafe Suit')).toBeNull();

    fireEvent.click(screen.getByRole('button', { name: /Hardlink Copies/i }));
    expect(singleHardlink).toHaveBeenCalledWith({
      gameId: 'genshin',
      keeperPath: 'v1/tex.dds',
      duplicatePaths: ['v2/tex.dds'],
      savedBytes: 4_000_000,
    });

    fireEvent.click(screen.getByRole('button', { name: /Hardlink All Eligible \(1\)/i }));
    await waitFor(() => {
      expect(commands.dupHardlinkInternalAsset).toHaveBeenCalledWith('genshin', 'v1/tex.dds', [
        'v2/tex.dds',
      ]);
    });
  });
});
