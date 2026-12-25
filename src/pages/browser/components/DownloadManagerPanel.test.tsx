import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { DownloadManagerPanel } from './DownloadManagerPanel';
import * as useBrowserStoreModule from '@/entities/browser';
import * as useDownloadsModule from '../hooks/useDownloads';
import type { BrowserDownloadItem } from '../types';

vi.mock('@/entities/browser');
vi.mock('../hooks/useDownloads');
vi.mock('@/app/store', () => ({
  useAppStore: Object.assign(
    vi.fn((selector: (state: { activeGameId: string }) => unknown) =>
      selector({ activeGameId: 'game-1' }),
    ),
    { getState: () => ({ setWorkspaceView: vi.fn() }) },
  ),
}));

const mockDownloads: BrowserDownloadItem[] = [
  {
    id: 'dl-1',
    game_id: 'game-1',
    filename: 'mod_pack.zip',
    status: 'finished',
    bytes_total: 100,
    bytes_received: 100,
    session_id: null,
    file_path: 'path',
    source_url: 'url',
    error_msg: null,
    can_resume: false,
    tab_label: null,
    queue_order: 1,
    started_at: 'now',
    finished_at: 'now',
  },
  {
    id: 'dl-2',
    game_id: 'game-1',
    filename: 'downloading.rar',
    status: 'in_progress',
    bytes_total: 200,
    bytes_received: 100,
    session_id: null,
    file_path: 'path',
    source_url: 'url',
    error_msg: null,
    can_resume: false,
    tab_label: null,
    queue_order: 2,
    started_at: 'now',
    finished_at: null,
  },
];

describe('DownloadManagerPanel', () => {
  const closeDownloadPanel = vi.fn();
  const deleteDownload = vi.fn();
  const cancelDownload = vi.fn();
  const retryDownload = vi.fn();
  const refreshDownloads = vi.fn();
  const renameDownload = vi.fn().mockResolvedValue(undefined);
  const openDownloadFile = vi.fn();
  const openDownloadLocation = vi.fn();

  beforeEach(() => {
    vi.clearAllMocks();

    // Default mocks
    vi.mocked(useBrowserStoreModule.useBrowserStore).mockReturnValue({
      isDownloadPanelOpen: true,
      closeDownloadPanel,
    });

    vi.mocked(useDownloadsModule.useDownloads).mockReturnValue({
      downloads: mockDownloads,
      deleteDownload,
      cancelDownload,
      retryDownload,
      renameDownload,
      openDownloadFile,
      openDownloadLocation,
      refreshDownloads,
      isRefreshing: false,
    } as never);
  });

  it('renders downloads correctly', () => {
    render(<DownloadManagerPanel layout="docked" />);
    expect(screen.getByText('mod_pack.zip')).toBeInTheDocument();
    expect(screen.getByText('Downloaded')).toBeInTheDocument();
    expect(screen.getByText('downloading.rar')).toBeInTheDocument();
    expect(screen.getByText('Downloading 50%')).toBeInTheDocument();
  });

  it('does not show any checkboxes', () => {
    render(<DownloadManagerPanel layout="docked" />);
    const checkboxes = screen.queryAllByRole('checkbox');
    expect(checkboxes).toHaveLength(0);
  });

  it('shows queue position and an indeterminate progress bar for downloads without a size', () => {
    const queued: BrowserDownloadItem = {
      ...mockDownloads[0],
      id: 'dl-queued',
      filename: 'queued.zip',
      status: 'requested',
      bytes_received: 0,
      bytes_total: null,
      started_at: '2026-08-31T01:00:00Z',
      finished_at: null,
    };
    const unknownSize: BrowserDownloadItem = {
      ...mockDownloads[1],
      id: 'dl-unknown-size',
      filename: 'streamed.rar',
      bytes_received: 50,
      bytes_total: null,
    };

    vi.mocked(useDownloadsModule.useDownloads).mockReturnValue({
      downloads: [unknownSize, queued],
      deleteDownload,
      cancelDownload,
      retryDownload,
      refreshDownloads,
      isRefreshing: false,
    } as never);

    render(<DownloadManagerPanel layout="docked" />);

    expect(screen.getByText('Queued #1')).toBeInTheDocument();
    expect(screen.getByText('Downloading')).toBeInTheDocument();
    const progressBars = screen.getAllByRole('progressbar');
    expect(progressBars[0]).not.toHaveAttribute('value');
  });

  it('refreshes the list and retries terminal failed downloads', () => {
    const failed: BrowserDownloadItem = {
      ...mockDownloads[0],
      id: 'dl-failed',
      filename: 'failed.zip',
      status: 'failed',
      error_msg: 'network error',
      finished_at: 'now',
    };

    vi.mocked(useDownloadsModule.useDownloads).mockReturnValue({
      downloads: [failed],
      deleteDownload,
      cancelDownload,
      retryDownload,
      refreshDownloads,
      isRefreshing: false,
    } as never);

    render(<DownloadManagerPanel layout="docked" />);

    fireEvent.click(screen.getByRole('button', { name: 'Refresh downloads' }));
    expect(refreshDownloads).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByRole('button', { name: 'Retry' }));
    expect(retryDownload).toHaveBeenCalledWith('dl-failed');
  });

  it('renders as a non-modal docked region without viewport positioning', () => {
    render(<DownloadManagerPanel layout="docked" />);

    const panel = screen.getByRole('complementary', { name: 'Downloads' });
    expect(panel).not.toHaveClass('fixed');
    expect(panel).toHaveClass('w-[380px]');
  });

  it('exposes inline open, folder, mod inbox, and remove actions for finished downloads', async () => {
    render(<DownloadManagerPanel layout="docked" />);

    fireEvent.click(screen.getByRole('button', { name: 'mod_pack.zip' }));
    expect(openDownloadFile).toHaveBeenCalledWith('dl-1');

    fireEvent.click(screen.getByRole('button', { name: 'Show in folder' }));
    expect(openDownloadLocation).toHaveBeenCalledWith('dl-1');

    expect(screen.getByRole('button', { name: 'Open Mod Inbox' })).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Remove from list' }));
    await waitFor(() => {
      expect(deleteDownload).toHaveBeenCalledWith({ id: 'dl-1', deleteFile: false });
    });
  });

  it('gates onClearFinished by hasClearable', () => {
    const clearFinishedDownloads = vi.fn();
    const clearableDownloads: BrowserDownloadItem[] = [
      { ...mockDownloads[0], status: 'failed', error_msg: 'network error' },
      mockDownloads[1],
    ];
    vi.mocked(useDownloadsModule.useDownloads).mockReturnValue({
      downloads: [mockDownloads[1]],
      deleteDownload,
      cancelDownload,
      retryDownload,
      clearFinishedDownloads,
      refreshDownloads,
      isRefreshing: false,
    } as never);

    const { rerender } = render(<DownloadManagerPanel layout="docked" />);
    expect(screen.queryByRole('button', { name: 'Clear finished' })).not.toBeInTheDocument();

    vi.mocked(useDownloadsModule.useDownloads).mockReturnValue({
      downloads: clearableDownloads,
      deleteDownload,
      cancelDownload,
      retryDownload,
      clearFinishedDownloads,
      refreshDownloads,
      isRefreshing: false,
    } as never);

    rerender(<DownloadManagerPanel layout="docked" />);
    fireEvent.click(screen.getByRole('button', { name: 'Clear finished' }));
    expect(clearFinishedDownloads).toHaveBeenCalledWith(clearableDownloads);
  });
});
