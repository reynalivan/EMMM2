import { describe, expect, it, vi, beforeEach } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { UndoPreviewModal } from './UndoPreviewModal';

const mockCommands = vi.hoisted(() => ({
  previewUndoHistoryAction: vi.fn(),
  openRecycleBin: vi.fn(),
}));

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: mockCommands,
}));

vi.mock('@/features/history', async () => {
  const display = await vi.importActual<typeof import('@/features/history/historyDisplay')>(
    '@/features/history/historyDisplay',
  );
  return {
    ...display,
    openRecycleBinSafe: () => {
      void mockCommands.openRecycleBin();
    },
  };
});

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, opts?: Record<string, unknown>) =>
      opts ? `${key}:${JSON.stringify(opts)}` : key,
  }),
}));

describe('UndoPreviewModal', () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it('renders nothing when historyId is null', () => {
    const { container } = render(
      <UndoPreviewModal historyId={null} onClose={vi.fn()} onConfirm={vi.fn()} />,
    );
    expect(container.firstChild).toBeNull();
  });

  it('loads preview, surfaces missing Recycle Bin option, and confirms with options', async () => {
    mockCommands.previewUndoHistoryAction.mockResolvedValue({
      history_id: 'h-1',
      action_kind: 'delete-mod',
      summary_text: 'Deleted TestMod',
      can_undo: true,
      blockers: ['One item missing from Recycle Bin'],
      warnings: [],
      delegated_command: null,
      has_recycle_bin_missing: true,
      safe_mode_blocked_count: 0,
      planned_steps: [
        {
          step_id: 's-1',
          sequence: 1,
          step_kind: 'move_to_recycle_bin',
          label: 'TestMod',
          can_undo: false,
          blocker: 'Not found in Recycle Bin',
          warning: null,
          requires_recycle_bin: true,
          recycle_bin_found: false,
        },
      ],
    });
    mockCommands.openRecycleBin.mockResolvedValue(undefined);
    const onConfirm = vi.fn().mockResolvedValue(undefined);
    const onClose = vi.fn();

    render(<UndoPreviewModal historyId="h-1" onClose={onClose} onConfirm={onConfirm} />);

    expect(await screen.findByText('Deleted TestMod')).toBeInTheDocument();
    expect(screen.getByText('One item missing from Recycle Bin')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'actions.open_recycle_bin' }));
    expect(mockCommands.openRecycleBin).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByLabelText('actions.skip_missing_recycle'));
    fireEvent.click(screen.getByLabelText('actions.allow_partial'));
    fireEvent.click(screen.getByRole('button', { name: 'actions.confirm_undo' }));

    await waitFor(() => {
      expect(onConfirm).toHaveBeenCalledWith('h-1', {
        allow_partial: true,
        skip_missing_recycle_bin: true,
      });
      expect(onClose).toHaveBeenCalledTimes(1);
    });
  });
});
