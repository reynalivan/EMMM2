import { beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, waitFor } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { offerQuickUndoToast } from './quickUndo';
import { useQuickUndoShortcut } from './useQuickUndoShortcut';

const mockCommands = vi.hoisted(() => ({
  listActionHistory: vi.fn(),
  previewUndoHistoryAction: vi.fn(),
  undoHistoryAction: vi.fn(),
  previewRedoHistoryAction: vi.fn(),
  redoHistoryAction: vi.fn(),
}));

const mockToast = vi.hoisted(() => ({
  withAction: vi.fn(),
  success: vi.fn(),
  warning: vi.fn(),
  error: vi.fn(),
}));

const mockStoreState = vi.hoisted(() => ({
  workspaceView: 'mods' as 'mods' | 'dashboard' | 'history',
  activeGameId: 'game-1' as string | null,
  setWorkspaceView: vi.fn(),
}));

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: mockCommands,
}));

vi.mock('@/shared/ui/toast', () => ({
  toast: mockToast,
}));

vi.mock('@/shared/lib/queryRefresh', () => ({
  publishQueryScopes: vi.fn().mockResolvedValue(undefined),
}));

vi.mock('@/app/store', () => ({
  useAppStore: {
    getState: () => mockStoreState,
  },
}));

function ShortcutHarness() {
  useQuickUndoShortcut(true);
  return (
    <div>
      <input data-testid="text-input" />
    </div>
  );
}

function renderHarness() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={client}>
      <ShortcutHarness />
    </QueryClientProvider>,
  );
}

describe('quickUndo and useQuickUndoShortcut', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockStoreState.workspaceView = 'mods';
    mockStoreState.activeGameId = 'game-1';
  });

  it('uses explicit historyId without calling listActionHistory and runs undo on click', async () => {
    const client = new QueryClient();
    mockCommands.previewUndoHistoryAction.mockResolvedValue({
      history_id: 'h-exact',
      can_undo: true,
      blockers: [],
      warnings: [],
      has_recycle_bin_missing: false,
      safe_mode_blocked_count: 0,
    });
    mockCommands.undoHistoryAction.mockResolvedValue({
      history_id: 'h-exact',
      inverse_history_id: 'h-inv',
      reverted_count: 1,
      skipped_count: 0,
      warnings: [],
      sync_warning: null,
    });

    await offerQuickUndoToast(client, 'game-1', 'rename', 'Renamed mod', 'h-exact');

    expect(mockCommands.listActionHistory).not.toHaveBeenCalled();
    expect(mockToast.withAction).toHaveBeenCalledTimes(1);
    const action = mockToast.withAction.mock.calls[0][2] as { onClick: () => void };
    action.onClick();

    await waitFor(() => {
      expect(mockCommands.undoHistoryAction).toHaveBeenCalledWith('h-exact', {
        allow_partial: false,
        skip_missing_recycle_bin: false,
      });
      expect(mockToast.withAction).toHaveBeenCalledWith(
        'success',
        expect.anything(),
        expect.objectContaining({ label: 'Redo' }),
        6000,
      );
    });
  });

  it('triggers redo via Ctrl+Y and Ctrl+Shift+Z on redoable history entries', async () => {
    renderHarness();
    mockCommands.listActionHistory.mockResolvedValue({
      items: [{ id: 'h-undone', status: 'undone', item_count: 1 }],
      total: 1,
      has_more: false,
    });
    mockCommands.previewRedoHistoryAction.mockResolvedValue({
      history_id: 'h-undone',
      can_undo: true,
      blockers: [],
      warnings: [],
      has_recycle_bin_missing: false,
      safe_mode_blocked_count: 0,
    });
    mockCommands.redoHistoryAction.mockResolvedValue({
      history_id: 'h-undone',
      inverse_history_id: 'h-redo',
      reverted_count: 1,
      skipped_count: 0,
      warnings: [],
      sync_warning: null,
    });

    fireEvent.keyDown(window, { key: 'y', ctrlKey: true });

    await waitFor(() => {
      expect(mockCommands.listActionHistory).toHaveBeenCalledWith({
        game_id: 'game-1',
        category: null,
        search: null,
        only_undoable: false,
        only_redoable: true,
        limit: 1,
        offset: 0,
      });
      expect(mockCommands.redoHistoryAction).toHaveBeenCalledWith('h-undone', {
        allow_partial: false,
        skip_missing_recycle_bin: false,
      });
    });

    mockCommands.redoHistoryAction.mockClear();
    fireEvent.keyDown(window, { key: 'z', ctrlKey: true, shiftKey: true });
    await waitFor(() => {
      expect(mockCommands.redoHistoryAction).toHaveBeenCalledWith('h-undone', {
        allow_partial: false,
        skip_missing_recycle_bin: false,
      });
    });
  });

  it('ignores Ctrl+Z inside text inputs and while a modal dialog is open', async () => {
    const { getByTestId } = renderHarness();
    fireEvent.keyDown(getByTestId('text-input'), { key: 'z', ctrlKey: true });
    expect(mockCommands.listActionHistory).not.toHaveBeenCalled();

    const dialog = document.createElement('div');
    dialog.setAttribute('role', 'dialog');
    dialog.setAttribute('aria-modal', 'true');
    document.body.appendChild(dialog);
    try {
      fireEvent.keyDown(window, { key: 'z', ctrlKey: true });
      expect(mockCommands.listActionHistory).not.toHaveBeenCalled();
    } finally {
      dialog.remove();
    }
  });

  it('routes Ctrl+Z to History when latest action has blockers', async () => {
    renderHarness();
    mockCommands.listActionHistory.mockResolvedValue({
      items: [{ id: 'h-blocked', can_undo: true }],
      total: 1,
      has_more: false,
    });
    mockCommands.previewUndoHistoryAction.mockResolvedValue({
      history_id: 'h-blocked',
      can_undo: false,
      blockers: ['Collision'],
      warnings: [],
      has_recycle_bin_missing: false,
      safe_mode_blocked_count: 0,
    });

    fireEvent.keyDown(window, { key: 'z', ctrlKey: true });

    await waitFor(() => {
      expect(mockToast.warning).toHaveBeenCalled();
      expect(mockStoreState.setWorkspaceView).toHaveBeenCalledWith('history');
    });
  });
});
