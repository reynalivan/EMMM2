import { describe, expect, it, vi, beforeEach } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { CheckpointPreviewModal } from './CheckpointPreviewModal';

const mockCommands = vi.hoisted(() => ({
  previewCheckpointRestore: vi.fn(),
}));

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: mockCommands,
}));

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, opts?: Record<string, unknown>) =>
      opts ? `${key}:${JSON.stringify(opts)}` : key,
  }),
}));

describe('CheckpointPreviewModal', () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it('loads checkpoint dry-run preview and confirms with selected scopes', async () => {
    mockCommands.previewCheckpointRestore.mockResolvedValue({
      checkpoint_id: 'cp-1',
      label: 'Before mass move',
      mods_to_enable: 2,
      mods_to_disable: 1,
      missing_mods: [],
      cold_storage_skipped: ['ColdMod'],
      locked_collections_skipped: ['LockedPreset'],
      objects_to_revert: 1,
      collections_to_restore: 0,
      safe_mode_excluded: 0,
      warnings: [],
    });
    const onConfirm = vi.fn().mockResolvedValue(undefined);
    const onClose = vi.fn();

    render(<CheckpointPreviewModal checkpointId="cp-1" onClose={onClose} onConfirm={onConfirm} />);

    expect(await screen.findByText('Before mass move')).toBeInTheDocument();
    expect(screen.getByText('preview.mods_to_enable:{"count":2}')).toBeInTheDocument();
    expect(screen.getByText('preview.cold_skipped:{"count":1}')).toBeInTheDocument();
    expect(screen.getByText('preview.locked_skipped:{"count":1}')).toBeInTheDocument();
    expect(
      screen.queryByText('preview.collections_to_restore:{"count":0}'),
    ).not.toBeInTheDocument();
    expect(screen.queryByText('preview.safe_excluded:{"count":0}')).not.toBeInTheDocument();

    fireEvent.click(screen.getByText('actions.more_options'));
    fireEvent.click(screen.getByLabelText('checkpoints.restore_collections'));
    fireEvent.click(screen.getByRole('button', { name: 'actions.confirm_restore' }));

    await waitFor(() => {
      expect(onConfirm).toHaveBeenCalledWith('cp-1', {
        restore_mod_states: true,
        restore_object_metadata: true,
        restore_collections: true,
      });
      expect(onClose).toHaveBeenCalledTimes(1);
    });
  });
});
