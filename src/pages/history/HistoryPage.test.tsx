import { describe, expect, it, vi, beforeEach } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import HistoryPage from './HistoryPage';

const mockCommands = vi.hoisted(() => ({
  listActionHistory: vi.fn(),
  getActionHistoryDetail: vi.fn(),
  listActionCheckpoints: vi.fn(),
  listCollectionRevisions: vi.fn(),
  createManualCheckpoint: vi.fn(),
  restoreCollectionRevision: vi.fn(),
  captureDailySnapshotNowCmd: vi.fn(),
  restoreKeyviewerBackup: vi.fn(),
  openRecycleBin: vi.fn(),
  previewUndoHistoryAction: vi.fn(),
  undoHistoryAction: vi.fn(),
  previewRedoHistoryAction: vi.fn(),
  redoHistoryAction: vi.fn(),
  previewCheckpointRestore: vi.fn(),
  restoreActionCheckpoint: vi.fn(),
  deleteActionCheckpoint: vi.fn(),
  setActionCheckpointPinned: vi.fn(),
}));

const mockSettings = vi.hoisted(() => ({
  safety: { runtime_safe_mode_by_game: { 'game-1': true } },
}));

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: mockCommands,
}));

vi.mock('@/entities/game', () => ({
  useActiveGame: () => ({ activeGame: { id: 'game-1', name: 'Genshin' } }),
}));

vi.mock('@/entities/settings', () => ({
  useSettings: () => ({ settings: mockSettings }),
}));

const mockSetWorkspaceView = vi.fn();
const mockSetSettingsTab = vi.fn();

vi.mock('@/app/store', () => ({
  useAppStore: (selector: (state: Record<string, unknown>) => unknown) =>
    selector({
      previousWorkspaceView: 'mods',
      setWorkspaceView: mockSetWorkspaceView,
      setSettingsTab: mockSetSettingsTab,
    }),
}));

vi.mock('@/features/history', async () => {
  const actual = await vi.importActual<typeof import('@/features/history/historyDisplay')>(
    '@/features/history/historyDisplay',
  );
  const iconMod = await vi.importActual<typeof import('@/features/history/HistoryCategoryIcon')>(
    '@/features/history/HistoryCategoryIcon',
  );
  const quickMod = await vi.importActual<typeof import('@/features/history/quickUndo')>(
    '@/features/history/quickUndo',
  );
  return {
    ...actual,
    ...iconMod,
    executeSafeRedo: quickMod.executeSafeRedo,
    executeSafeUndo: quickMod.executeSafeUndo,
    openRecycleBinSafe: quickMod.openRecycleBinSafe,
    refreshAfterHistoryUndo: vi.fn().mockResolvedValue(undefined),
  };
});

vi.mock('@/shared/lib/queryRefresh', () => ({
  publishQueryScopes: vi.fn().mockResolvedValue(undefined),
}));

vi.mock('@tanstack/react-virtual', () => ({
  useVirtualizer: ({ count }: { count: number }) => ({
    getTotalSize: () => count * 68,
    getVirtualItems: () =>
      Array.from({ length: count }, (_, index) => ({
        index,
        start: index * 68,
        size: 68,
        key: index,
      })),
  }),
}));

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, opts?: Record<string, unknown>) =>
      opts ? `${key}:${JSON.stringify(opts)}` : key,
    i18n: { language: 'en' },
  }),
}));

function renderPage() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={client}>
      <HistoryPage />
    </QueryClientProvider>,
  );
}

describe('HistoryPage', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockCommands.listActionHistory.mockResolvedValue({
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
    mockCommands.getActionHistoryDetail.mockResolvedValue({
      entry: {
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
      steps: [
        {
          id: 'step-1',
          history_id: 'h-safe',
          sequence: 0,
          step_kind: 'rename_path',
          target_scope: 'mod',
          old_path: 'E:/Mods/OldMod',
          new_path: 'E:/Mods/SafeMod',
          quarantine_path: null,
          expected_identity: null,
          before_json: null,
          after_json: null,
          status: 'applied',
        },
      ],
    });
    mockCommands.listActionCheckpoints.mockResolvedValue([]);
    mockCommands.listCollectionRevisions.mockResolvedValue([
      {
        id: 'rev-locked',
        collection_id: 'col-1',
        game_id: 'game-1',
        revision_kind: 'pre_apply',
        name: 'Locked Preset',
        is_safe: true,
        is_locked: true,
        sync_ini_preferences: false,
        display_mod_count: 3,
        history_id: null,
        created_at: '2026-12-20T00:02:00Z',
      },
      {
        id: 'rev-unsafe',
        collection_id: 'col-2',
        game_id: 'game-1',
        revision_kind: 'pre_save',
        name: 'Secret Unsafe Preset',
        is_safe: false,
        is_locked: false,
        sync_ini_preferences: false,
        display_mod_count: 2,
        history_id: null,
        created_at: '2026-12-20T00:03:00Z',
      },
    ]);
    mockCommands.captureDailySnapshotNowCmd.mockResolvedValue({
      filename: 'emmm-snapshot-20261220-120000.json.gz',
      created_at_utc: '2026-12-20T12:00:00Z',
      size_bytes: 1024,
      game_count: 1,
      collection_count: 1,
    });
  });

  it('masks unsafe history entries when Safe Mode is active', async () => {
    renderPage();

    expect(await screen.findByText('Renamed SafeMod')).toBeInTheDocument();
    expect(screen.queryByText('Toggled SecretMod')).not.toBeInTheDocument();
    expect(screen.getByText('preview.safe_mode_masked')).toBeInTheDocument();
  });

  it('renders merged Recovery tab with preset revision lock guard and link to Settings maintenance', async () => {
    renderPage();

    fireEvent.click(screen.getByRole('tab', { name: 'tabs.recovery' }));
    fireEvent.click(screen.getByText('revisions.title'));
    expect(await screen.findByText('Locked Preset')).toBeInTheDocument();
    expect(screen.queryByText('Secret Unsafe Preset')).not.toBeInTheDocument();
    const restoreButtons = screen.getAllByRole('button', { name: 'actions.restore' });
    expect(restoreButtons[0]).toBeDisabled();
    expect(restoreButtons[1]).toBeDisabled();

    fireEvent.click(screen.getByTestId('history-open-backup-settings'));
    expect(mockSetSettingsTab).toHaveBeenCalledWith('maintenance');
    expect(mockSetWorkspaceView).toHaveBeenCalledWith('settings');

    fireEvent.click(screen.getByRole('button', { name: 'actions.snapshot_now' }));
    await waitFor(() => {
      expect(mockCommands.captureDailySnapshotNowCmd).toHaveBeenCalledTimes(1);
    });
  });

  it('does not render a duplicate in-page back button (navigation lives in TopBar)', async () => {
    renderPage();
    expect(await screen.findByText('Renamed SafeMod')).toBeInTheDocument();
    expect(screen.queryByTestId('history-back-btn')).not.toBeInTheDocument();
  });

  it('expands step detail drawer with short human-readable labels via getActionHistoryDetail', async () => {
    renderPage();

    expect(await screen.findByText('Renamed SafeMod')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'activity.details_toggle' }));
    expect(await screen.findByTestId('history-detail-drawer')).toBeInTheDocument();
    expect(screen.getByText('OldMod → SafeMod')).toBeInTheDocument();
    expect(mockCommands.getActionHistoryDetail).toHaveBeenCalledWith('h-safe');
  });

  it('performs 1-click undo directly for a clean single-item change', async () => {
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
    renderPage();

    expect(await screen.findByText('Renamed SafeMod')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'actions.undo' }));
    await waitFor(() => {
      expect(mockCommands.undoHistoryAction).toHaveBeenCalledWith('h-safe', {
        allow_partial: false,
        skip_missing_recycle_bin: false,
      });
    });
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('shows Redo button on undone entries and triggers redoHistoryAction', async () => {
    mockCommands.listActionHistory.mockResolvedValue({
      items: [
        {
          id: 'h-undone',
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
          created_at: '2026-12-20T00:00:00Z',
          undone_at: '2026-12-20T00:01:00Z',
        },
      ],
      total: 1,
      has_more: false,
    });
    mockCommands.previewRedoHistoryAction.mockResolvedValue({
      history_id: 'h-undone',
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
      history_id: 'h-undone',
      inverse_history_id: 'h-redo',
      reverted_count: 1,
      skipped_count: 0,
      warnings: [],
      sync_warning: null,
    });

    renderPage();
    expect(await screen.findByText('Renamed UndoneMod')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'actions.redo' }));
    await waitFor(() => {
      expect(mockCommands.redoHistoryAction).toHaveBeenCalledWith('h-undone', {
        allow_partial: false,
        skip_missing_recycle_bin: false,
      });
    });
  });

  it('toggles checkpoint pin state via setActionCheckpointPinned', async () => {
    mockCommands.listActionCheckpoints.mockResolvedValue([
      {
        id: 'cp-1',
        game_id: 'game-1',
        label: 'Before Sort',
        source_kind: 'manual',
        is_pinned: false,
        mod_count: 10,
        object_count: 2,
        collection_count: 1,
        size_bytes: 512,
        created_at: '2026-12-20T00:00:00Z',
      },
    ]);
    mockCommands.setActionCheckpointPinned.mockResolvedValue(undefined);

    renderPage();
    fireEvent.click(screen.getByRole('tab', { name: 'tabs.recovery' }));
    expect(await screen.findByText('Before Sort')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'actions.pin' }));
    await waitFor(() => {
      expect(mockCommands.setActionCheckpointPinned).toHaveBeenCalledWith('cp-1', true);
    });
  });
});
