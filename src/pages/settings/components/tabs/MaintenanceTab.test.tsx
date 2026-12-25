/* eslint-disable @typescript-eslint/no-explicit-any */
import { render, screen, fireEvent, waitFor } from '@/tests/testing/test-utils';
import { describe, it, expect, vi, beforeEach } from 'vitest';
import MaintenanceTab from './MaintenanceTab';
import { invoke } from '@tauri-apps/api/core';
import { useAppStore } from '@/app/store';

const mockNavigate = vi.fn();
vi.mock('react-router-dom', () => ({
  useNavigate: () => mockNavigate,
}));

vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(),
}));

const mockAddToast = vi.fn();
vi.mock('@/shared/ui/toast', () => ({
  useToastStore: (selector?: (state: { addToast: typeof mockAddToast }) => unknown) => {
    const state = { addToast: mockAddToast };
    return selector ? selector(state) : state;
  },
}));

const mockRunMaintenance = vi.fn();
vi.mock('@/entities/settings', () => ({
  useSettings: () => ({
    runMaintenance: mockRunMaintenance,
  }),
}));

if (!HTMLDialogElement.prototype.showModal) {
  HTMLDialogElement.prototype.showModal = function () {
    this.setAttribute('open', '');
  };
}
if (!HTMLDialogElement.prototype.close) {
  HTMLDialogElement.prototype.close = function () {
    this.removeAttribute('open');
  };
}

vi.mock('../../../scanner/components/DedupFeature', () => ({
  default: () => <div data-testid="dedup-feature">DedupFeature</div>,
}));

describe('MaintenanceTab (TC-04)', () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it('triggers maintenance hook correctly', () => {
    render(<MaintenanceTab />);
    fireEvent.click(screen.getByRole('button', { name: /Run Maintenance/i }));
    expect(mockRunMaintenance).toHaveBeenCalled();
  });

  it('triggers Clear App Caches command for thumbnails and translations', async () => {
    (invoke as any).mockImplementation((cmd: string) => {
      if (cmd === 'clear_old_thumbnails') return Promise.resolve('12');
      if (cmd === 'clear_translation_cache_cmd') return Promise.resolve(null);
      return Promise.resolve(null);
    });
    render(<MaintenanceTab />);

    fireEvent.click(screen.getByRole('button', { name: /Clear App Caches/i }));

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith('clear_old_thumbnails');
      expect(invoke).toHaveBeenCalledWith('clear_translation_cache_cmd');
      expect(mockAddToast).toHaveBeenCalledWith(
        'success',
        'Cleared 12 old thumbnails and translation cache.',
      );
    });
  });

  it('handles Database Reset with modal confirmation and navigation', async () => {
    (invoke as any).mockResolvedValue(true);

    // We mock localStorage
    const spyRemoveItem = vi.spyOn(Storage.prototype, 'removeItem');

    render(<MaintenanceTab />);

    // Click initial button to open Modal
    fireEvent.click(screen.getByRole('button', { name: /Reset & Re-Setup/i }));

    // Inside modal, click confirm
    fireEvent.click(screen.getByRole('button', { name: /Yes, Reset Everything/i }));

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith('reset_database');
      expect(spyRemoveItem).toHaveBeenCalledWith('vibecode-storage');
      expect(mockAddToast).toHaveBeenCalledWith(
        'success',
        expect.stringContaining('Database reset'),
      );
    });
  });

  it('exposes Open Log Viewer button inside Maintenance without verbose hint', () => {
    const listener = vi.fn();
    window.addEventListener('emmm:open-log-drawer', listener);
    try {
      render(<MaintenanceTab />);
      expect(screen.queryByRole('button', { name: /Disable All Mods/i })).not.toBeInTheDocument();
      fireEvent.click(screen.getByRole('button', { name: /Open Live Log Viewer/i }));
      expect(listener).toHaveBeenCalledTimes(1);
    } finally {
      window.removeEventListener('emmm:open-log-drawer', listener);
    }
  });

  it('shows learned hash stats and clears learned hashes for the active game', async () => {
    useAppStore.setState({ activeGameId: 'game-1' });
    (invoke as any).mockImplementation((cmd: string) => {
      if (cmd === 'list_preview_metadata_backups') {
        return Promise.resolve([]);
      }
      if (cmd === 'get_learned_hash_stats_cmd') {
        return Promise.resolve({ count: 7 });
      }
      if (cmd === 'clear_learned_object_hashes_cmd') {
        return Promise.resolve(7);
      }
      if (cmd === 'list_preview_metadata_backups') {
        return Promise.resolve([]);
      }
      return Promise.resolve(null);
    });

    try {
      render(<MaintenanceTab />);
      await waitFor(() => {
        expect(invoke).toHaveBeenCalledWith('get_learned_hash_stats_cmd', { gameId: 'game-1' });
        expect(screen.getByText(/7 learned hash/i)).toBeInTheDocument();
      });

      fireEvent.click(screen.getByRole('button', { name: /Clear Learned Hashes/i }));
      await waitFor(() => {
        expect(invoke).toHaveBeenCalledWith('clear_learned_object_hashes_cmd', {
          gameId: 'game-1',
        });
        expect(mockAddToast).toHaveBeenCalledWith('success', expect.stringContaining('7'));
      });
    } finally {
      useAppStore.setState({ activeGameId: null });
    }
  });

  it('lists and restores preview & metadata backups with confirmation', async () => {
    useAppStore.setState({ activeGameId: 'game-1' });
    (invoke as any).mockImplementation((cmd: string) => {
      if (cmd === 'list_preview_metadata_backups') {
        return Promise.resolve([
          {
            filename: 'preview-backup-game-1-20261223.zip',
            game_id: 'game-1',
            created_at_utc: '2026-12-23T10:00:00',
            file_count: 4,
            archive_bytes: 2048,
          },
        ]);
      }
      if (cmd === 'restore_preview_metadata_backup') {
        return Promise.resolve({
          restored_count: 3,
          skipped_missing: ['missing-mod'],
          skipped_invalid: [],
        });
      }
      return Promise.resolve(null);
    });

    try {
      render(<MaintenanceTab />);
      await waitFor(() => {
        expect(invoke).toHaveBeenCalledWith('list_preview_metadata_backups', { gameId: 'game-1' });
        expect(screen.getByText('preview-backup-game-1-20261223.zip')).toBeInTheDocument();
      });

      fireEvent.click(screen.getByRole('button', { name: /^Restore$/i }));
      expect(screen.getByText(/Restore preview & metadata backup\?/i)).toBeInTheDocument();

      fireEvent.click(screen.getByRole('button', { name: /Restore Backup/i }));
      await waitFor(() => {
        expect(invoke).toHaveBeenCalledWith('restore_preview_metadata_backup', {
          gameId: 'game-1',
          filename: 'preview-backup-game-1-20261223.zip',
        });
        expect(mockAddToast).toHaveBeenCalledWith('success', expect.stringContaining('Restored 3'));
      });
    } finally {
      useAppStore.setState({ activeGameId: null });
    }
  });
});
