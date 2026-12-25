import { describe, expect, it, vi, beforeEach } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { createRef, type HTMLAttributes } from 'react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { HistoryQuickPopover } from './HistoryQuickPopover';

const mockCommands = vi.hoisted(() => ({
  listActionHistory: vi.fn(),
  previewUndoHistoryAction: vi.fn(),
  undoHistoryAction: vi.fn(),
  previewRedoHistoryAction: vi.fn(),
  redoHistoryAction: vi.fn(),
  openRecycleBin: vi.fn(),
}));

const mockSettings = vi.hoisted(() => ({
  safety: { runtime_safe_mode_by_game: { 'game-1': true } },
}));

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: mockCommands,
}));

vi.mock('@/entities/settings', () => ({
  useSettings: () => ({ settings: mockSettings }),
}));

vi.mock('./quickUndo', async () => {
  const actual = await vi.importActual<typeof import('./quickUndo')>('./quickUndo');
  return {
    ...actual,
    refreshAfterHistoryUndo: vi.fn().mockResolvedValue(undefined),
  };
});

vi.mock('@/shared/ui/liquid', () => ({
  LiquidSurface: ({
    children,
    className,
    liquidRole: _liquidRole,
    contentClassName: _contentClassName,
    ...props
  }: HTMLAttributes<HTMLDivElement> & { liquidRole?: string; contentClassName?: string }) => (
    <div className={className} {...props}>
      {children}
    </div>
  ),
}));

vi.mock('react-i18next', async (importOriginal) => ({
  ...(await importOriginal<typeof import('react-i18next')>()),
  useTranslation: () => ({
    t: (key: string, opts?: Record<string, unknown>) =>
      opts ? `${key}:${JSON.stringify(opts)}` : key,
    i18n: { language: 'en' },
  }),
}));

function renderPopover(props?: {
  open?: boolean;
  onClose?: () => void;
  onOpenFullHistory?: () => void;
}) {
  const anchorRef = createRef<HTMLButtonElement>();
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const onClose = props?.onClose ?? vi.fn();
  const onOpenFullHistory = props?.onOpenFullHistory ?? vi.fn();
  render(
    <QueryClientProvider client={client}>
      <button ref={anchorRef} type="button">
        Anchor
      </button>
      <HistoryQuickPopover
        open={props?.open ?? true}
        gameId="game-1"
        anchorRef={anchorRef}
        onClose={onClose}
        onOpenFullHistory={onOpenFullHistory}
      />
    </QueryClientProvider>,
  );
  return { onClose, onOpenFullHistory };
}

describe('HistoryQuickPopover', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockCommands.listActionHistory.mockImplementation((filter: { only_redoable?: boolean }) => {
      if (filter.only_redoable) {
        return Promise.resolve({ items: [], total: 0, has_more: false });
      }
      return Promise.resolve({
        items: [
          {
            id: 'h-safe',
            game_id: 'game-1',
            category: 'rename',
            action_kind: 'rename-mod',
            summary_text: 'Renamed SafeMod',
            summary_params_json: '{}',
            status: 'undoable',
            can_undo: true,
            item_count: 1,
            checkpoint_id: null,
            undo_parent_id: null,
            delegated_rollback_ref: null,
            contains_unsafe: false,
            created_at: '2026-12-20T00:00:00Z',
            undone_at: null,
          },
          {
            id: 'h-nsfw',
            game_id: 'game-1',
            category: 'toggle',
            action_kind: 'toggle-mod',
            summary_text: 'Toggled SecretMod',
            summary_params_json: '{}',
            status: 'undoable',
            can_undo: true,
            item_count: 1,
            checkpoint_id: null,
            undo_parent_id: null,
            delegated_rollback_ref: null,
            contains_unsafe: true,
            created_at: '2026-12-20T00:01:00Z',
            undone_at: null,
          },
        ],
        total: 2,
        has_more: false,
      });
    });
  });

  it('loads recent undoable changes and masks unsafe items in Safe Mode', async () => {
    renderPopover();

    expect(await screen.findByText('Renamed SafeMod')).toBeInTheDocument();
    expect(screen.queryByText('Toggled SecretMod')).not.toBeInTheDocument();
    expect(screen.getByText('preview.safe_mode_masked')).toBeInTheDocument();
    expect(mockCommands.listActionHistory).toHaveBeenCalledWith({
      game_id: 'game-1',
      category: null,
      search: null,
      only_undoable: true,
      limit: 8,
      offset: 0,
    });
  });

  it('performs 1-click undo for a clean single-item entry', async () => {
    mockCommands.previewUndoHistoryAction.mockResolvedValue({
      history_id: 'h-safe',
      action_kind: 'rename-mod',
      summary_text: 'Renamed SafeMod',
      can_undo: true,
      blockers: [],
      warnings: [],
      delegated_command: null,
      has_recycle_bin_missing: false,
      safe_mode_blocked_count: 0,
      planned_steps: [],
    });
    mockCommands.undoHistoryAction.mockResolvedValue({
      history_id: 'h-safe',
      inverse_history_id: 'h-inv',
      reverted_count: 1,
      skipped_count: 0,
      warnings: [],
      sync_warning: null,
    });
    renderPopover();

    expect(await screen.findByText('Renamed SafeMod')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'actions.undo' }));

    await waitFor(() => {
      expect(mockCommands.undoHistoryAction).toHaveBeenCalledWith('h-safe', {
        allow_partial: false,
        skip_missing_recycle_bin: false,
      });
    });
  });

  it('shows quick Redo button when a redoable entry exists and invokes redoHistoryAction', async () => {
    mockCommands.listActionHistory.mockImplementation((filter: { only_redoable?: boolean }) => {
      if (filter.only_redoable) {
        return Promise.resolve({
          items: [
            {
              id: 'h-redoable',
              game_id: 'game-1',
              category: 'rename',
              action_kind: 'rename-mod',
              summary_text: 'Renamed UndoneMod',
              summary_params_json: '{}',
              status: 'undone',
              can_undo: false,
              item_count: 1,
              checkpoint_id: null,
              undo_parent_id: null,
              delegated_rollback_ref: null,
              contains_unsafe: false,
              created_at: '2026-12-20T00:02:00Z',
              undone_at: '2026-12-20T00:03:00Z',
            },
          ],
          total: 1,
          has_more: false,
        });
      }
      return Promise.resolve({ items: [], total: 0, has_more: false });
    });
    mockCommands.previewRedoHistoryAction.mockResolvedValue({
      history_id: 'h-redoable',
      action_kind: 'rename-mod',
      summary_text: 'Renamed UndoneMod',
      can_undo: true,
      blockers: [],
      warnings: [],
      delegated_command: null,
      has_recycle_bin_missing: false,
      safe_mode_blocked_count: 0,
      planned_steps: [],
    });
    mockCommands.redoHistoryAction.mockResolvedValue({
      history_id: 'h-redoable',
      inverse_history_id: 'h-redone',
      reverted_count: 1,
      skipped_count: 0,
      warnings: [],
      sync_warning: null,
    });

    renderPopover();
    const redoBtn = await screen.findByRole('button', { name: 'actions.redo' });
    fireEvent.click(redoBtn);

    await waitFor(() => {
      expect(mockCommands.redoHistoryAction).toHaveBeenCalledWith('h-redoable', {
        allow_partial: false,
        skip_missing_recycle_bin: false,
      });
    });
  });

  it('opens full History page and closes on Escape', async () => {
    const { onClose, onOpenFullHistory } = renderPopover();

    expect(await screen.findByTestId('history-quick-popover')).toBeInTheDocument();
    fireEvent.keyDown(document, { key: 'Escape' });
    expect(onClose).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByTestId('history-popover-see-all'));
    expect(onOpenFullHistory).toHaveBeenCalledTimes(1);
  });
});
