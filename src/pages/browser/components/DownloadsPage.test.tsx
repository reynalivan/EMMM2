import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render as rtlRender, screen, waitFor } from '@testing-library/react';
import type { ReactElement } from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import DownloadsPage from './DownloadsPage';
import type { BrowserDownloadItem } from '../types';

function render(ui: ReactElement) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return rtlRender(<QueryClientProvider client={client}>{ui}</QueryClientProvider>);
}

const setWorkspaceView = vi.fn();
const pauseDownload = vi.fn();
const resumeDownload = vi.fn();
const reorderQueuedDownload = vi.fn();
const cancelDownload = vi.fn();
const deleteDownload = vi.fn();
const browserSetDownloadsSuspended = vi.fn(async (next: boolean) => next);
const browserSetDownloadBandwidthLimit = vi.fn(async (next: number) => next);
let downloads: BrowserDownloadItem[] = [];

vi.mock('@/app/store', () => ({
  useAppStore: (selector: (state: { setWorkspaceView: typeof setWorkspaceView }) => unknown) =>
    selector({ setWorkspaceView }),
}));

vi.mock('@/entities/settings', () => ({
  useSettings: () => ({ settings: { download_bandwidth_limit_bps: 0 } }),
}));

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    browserGetDownloadsSuspended: vi.fn().mockResolvedValue(false),
    browserGetMaxCacheSizeGb: vi.fn().mockResolvedValue(0),
    browserSetDownloadsSuspended: (next: boolean) => browserSetDownloadsSuspended(next),
    browserSetDownloadBandwidthLimit: (next: number) => browserSetDownloadBandwidthLimit(next),
  },
}));

vi.mock('../hooks/useDownloads', () => ({
  useDownloads: () => ({
    downloads,
    deleteDownload,
    cancelDownload,
    pauseDownload,
    resumeDownload,
    reorderQueuedDownload,
    retryDownload: vi.fn(),
    refreshDownloads: vi.fn(),
    isRefreshing: false,
  }),
}));

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) =>
      ({
        'downloads.open_mod_inbox': 'Open Mod Inbox',
        'downloads.open_browser': 'Web Browser',
        'return_banner.back_to_discover': 'Back to Discover',
        'downloads.refresh': 'Refresh downloads',
        'downloads.empty': 'No downloads yet',
        'downloads.description': 'Track downloads and send files to Mod Inbox.',
      })[key] ?? key,
  }),
  initReactI18next: { type: '3rdParty', init: vi.fn() },
}));

describe('DownloadsPage', () => {
  beforeEach(() => {
    setWorkspaceView.mockReset();
    vi.clearAllMocks();
    downloads = [];
    document.body.innerHTML = '<div id="topbar-actions-portal"></div>';
  });

  it('hides redundant Back to Discover, Web Browser, and Open Mod Inbox toolbar buttons', () => {
    render(<DownloadsPage />);

    expect(screen.queryByRole('button', { name: 'Back to Discover' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Web Browser' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Open Mod Inbox' })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Refresh downloads' })).toBeInTheDocument();
  });

  it('shows the page context in the shared frame', () => {
    render(<DownloadsPage />);

    expect(screen.getByText('Track downloads and send files to Mod Inbox.')).toBeInTheDocument();
  });

  it.each(['in_progress', 'paused', 'failed'] as const)(
    'provides native transfer controls for one %s item',
    (status) => {
      downloads = [
        {
          id: 'native-1',
          game_id: 'game-1',
          session_id: null,
          filename: 'pack.zip',
          file_path: 'C:/Downloads/pack.zip',
          source_url: 'https://example.com/pack.zip',
          status,
          bytes_total: 100,
          bytes_received: 10,
          error_msg: null,
          can_resume: true,
          tab_label: 'browser-tab-1',
          queue_order: 1,
          started_at: '2026-10-09',
          finished_at: null,
        },
      ];
      render(<DownloadsPage />);
      if (status === 'in_progress') {
        fireEvent.click(screen.getByRole('button', { name: 'downloads.pause_title' }));
        expect(pauseDownload).toHaveBeenCalledWith('native-1');
      } else {
        fireEvent.click(screen.getByRole('button', { name: 'downloads.resume_title' }));
        expect(resumeDownload).toHaveBeenCalledWith('native-1');
      }
      if (status === 'paused' || status === 'failed') {
        fireEvent.click(screen.getByRole('button', { name: 'downloads.cancel_title' }));
        expect(cancelDownload).toHaveBeenCalledWith('native-1');
      }
      expect(screen.queryByRole('button', { name: 'downloads.actions_menu' })).toBeNull();
    },
  );

  it('shows mapped error reason and per-item Mod Inbox shortcut on finished rows', () => {
    downloads = [
      {
        id: 'dl-failed-challenge',
        game_id: 'game-1',
        session_id: null,
        filename: 'broken.zip',
        file_path: 'C:/Downloads/broken.zip',
        source_url: 'https://example.com/broken.zip',
        status: 'failed',
        bytes_total: 0,
        bytes_received: 0,
        error_msg: 'download.html_challenge',
        can_resume: false,
        tab_label: null,
        queue_order: 1,
        started_at: '2026-10-09',
        finished_at: null,
      },
      {
        id: 'dl-finished-ready',
        game_id: 'game-1',
        session_id: null,
        filename: 'ready.zip',
        file_path: 'C:/Downloads/ready.zip',
        source_url: 'https://example.com/ready.zip',
        status: 'finished',
        bytes_total: 100,
        bytes_received: 100,
        error_msg: null,
        can_resume: false,
        tab_label: null,
        queue_order: 2,
        started_at: '2026-10-09',
        finished_at: '2026-10-09',
      },
    ];
    render(<DownloadsPage />);
    expect(screen.getByText('downloads.failure.html_challenge')).toBeInTheDocument();
    expect(screen.getByText('downloads.speed')).toBeInTheDocument();
    expect(screen.getByText('downloads.current_transfers')).toBeInTheDocument();
    expect(screen.getByText('downloads.ready_packs')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('tab', { name: /downloads\.filter\.ready/ }));
    expect(screen.queryByText('broken.zip')).not.toBeInTheDocument();
    expect(screen.getByText('ready.zip')).toBeInTheDocument();

    const rowInboxButtons = screen.getAllByRole('button', { name: 'Open Mod Inbox' });
    fireEvent.click(rowInboxButtons[rowInboxButtons.length - 1]);
    expect(setWorkspaceView).toHaveBeenCalledWith('mod-inbox');
  });

  it('flags missing finished files and offers a direct Remove from list action', () => {
    downloads = [
      {
        id: 'dl-missing',
        game_id: 'game-1',
        session_id: null,
        filename: 'vanished.zip',
        file_path: 'C:/Downloads/vanished.zip',
        source_url: 'https://example.com/vanished.zip',
        status: 'finished',
        bytes_total: 100,
        bytes_received: 100,
        error_msg: null,
        can_resume: false,
        tab_label: null,
        queue_order: 1,
        started_at: '2026-10-09',
        finished_at: '2026-10-09',
        file_missing: true,
      },
    ];
    render(<DownloadsPage />);
    expect(screen.getByText('downloads.status.missing')).toBeInTheDocument();
    expect(screen.getByText('downloads.file_missing_hint')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Open Mod Inbox' })).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'downloads.remove_from_list' }));
    expect(deleteDownload).toHaveBeenCalledWith({ id: 'dl-missing', deleteFile: false });
  });

  it('wires Pause All, bandwidth throttle presets, and Move to Top for queued items', async () => {
    downloads = [
      {
        id: 'dl-q1',
        game_id: 'game-1',
        session_id: null,
        filename: 'first.zip',
        file_path: 'C:/Downloads/first.zip',
        source_url: 'https://example.com/first.zip',
        status: 'requested',
        bytes_total: 100,
        bytes_received: 0,
        error_msg: null,
        can_resume: false,
        tab_label: null,
        queue_order: 1,
        started_at: '2026-10-09',
        finished_at: null,
      },
      {
        id: 'dl-q2',
        game_id: 'game-1',
        session_id: null,
        filename: 'second.zip',
        file_path: 'C:/Downloads/second.zip',
        source_url: 'https://example.com/second.zip',
        status: 'requested',
        bytes_total: 100,
        bytes_received: 0,
        error_msg: null,
        can_resume: false,
        tab_label: null,
        queue_order: 2,
        started_at: '2026-10-09',
        finished_at: null,
      },
    ];
    render(<DownloadsPage />);

    fireEvent.click(screen.getByRole('button', { name: 'downloads.pause_all' }));
    await waitFor(() => expect(browserSetDownloadsSuspended).toHaveBeenCalledWith(true));

    fireEvent.change(screen.getByRole('combobox', { name: 'downloads.throttle_label' }), {
      target: { value: String(5 * 1024 * 1024) },
    });
    await waitFor(() =>
      expect(browserSetDownloadBandwidthLimit).toHaveBeenCalledWith(5 * 1024 * 1024),
    );

    fireEvent.click(screen.getByRole('button', { name: 'downloads.move_to_top' }));
    expect(reorderQueuedDownload).toHaveBeenCalledWith({ id: 'dl-q2', beforeId: null });
    await waitFor(() =>
      expect(screen.getByRole('button', { name: 'downloads.resume_all' })).toBeInTheDocument(),
    );
  });
});
