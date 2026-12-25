import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { ConflictInfo } from '@/entities/workspace';
import ConflictModal from './ConflictModal';

const mocks = vi.hoisted(() => ({
  bulkToggle: vi.fn(),
  setIgnoredGroups: vi.fn(),
  openInExplorer: vi.fn(),
  getActiveModConflicts: vi.fn(),
  isPending: false,
  ignoredGroupsPending: false,
}));

vi.mock('../../shared/lib/hooks/useDialogSync', () => ({
  useDialogSync: vi.fn(),
}));

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, values?: Record<string, unknown>) => {
      const value = values?.name ?? values?.count ?? values?.error;
      return value === undefined ? key : `${key}:${String(value)}`;
    },
  }),
}));

vi.mock('../mod-runtime/hooks/useBulkModMutations', () => ({
  useBulkToggle: () => ({ mutateAsync: mocks.bulkToggle, isPending: mocks.isPending }),
}));

vi.mock('../mod-runtime/hooks/useFolderMutations', () => ({
  useSetActiveModConflictGroupsIgnored: () => ({
    mutateAsync: mocks.setIgnoredGroups,
    isPending: mocks.ignoredGroupsPending,
  }),
}));

vi.mock('../../shared/api/tauri/bindings', () => ({
  commands: {
    openInExplorer: (...args: unknown[]) => mocks.openInExplorer(...args),
    getActiveModConflicts: (...args: unknown[]) => mocks.getActiveModConflicts(...args),
  },
}));

vi.mock('../../shared/lib/appError', () => ({
  formatAppError: (error: unknown) => String(error),
}));

vi.mock('@/entities/mod', () => ({
  ModThumbnail: ({ gameId, folderPath }: { gameId: string; folderPath?: string | null }) => (
    <div data-testid="mod-thumbnail" data-game-id={gameId} data-folder-path={folderPath} />
  ),
}));

const conflict: ConflictInfo = {
  hash: 'abcdef12',
  section_name: 'TextureOverrideBody',
  mod_paths: ['E:/Mods/ModA', 'E:/Mods/ModB'],
  is_active: true,
  kind: 'resource_hash',
  certainty: 'potential',
  has_conditional_evidence: true,
  evidence: [
    {
      mod_path: 'E:/Mods/ModA',
      source_path: 'E:/Mods/ModA/config.ini',
      section_name: 'TextureOverrideBody',
      namespace: 'Alice',
      condition: '$active',
      priority: 7,
      match_first_index: 0,
      shader_stage: null,
    },
    {
      mod_path: 'E:/Mods/ModB',
      source_path: 'E:/Mods/ModB/config.ini',
      section_name: 'TextureOverrideBody',
      namespace: null,
      condition: null,
      priority: null,
      match_first_index: 0,
      shader_stage: null,
    },
  ],
};

describe('ConflictModal', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mocks.isPending = false;
    mocks.ignoredGroupsPending = false;
    mocks.openInExplorer.mockResolvedValue(undefined);
    mocks.getActiveModConflicts.mockReset().mockResolvedValue([]);
    mocks.setIgnoredGroups.mockResolvedValue(undefined);
    mocks.bulkToggle.mockResolvedValue({
      success: ['E:/Mods/DISABLED ModB'],
      failures: [],
      cancelled: false,
      unprocessed_count: 0,
      collection_impact: {
        affected_collection_count: 0,
        affected_collection_names: [],
        rewritten_paths: [],
        missing_paths: [],
      },
      path_rewrites: [{ old_path: 'E:/Mods/ModB', new_path: 'E:/Mods/DISABLED ModB' }],
    });
  });

  it.each(['bulk', 'ignore'] as const)(
    'prevents native cancellation while %s mutation is pending',
    (operation) => {
      mocks.isPending = operation === 'bulk';
      mocks.ignoredGroupsPending = operation === 'ignore';
      const onClose = vi.fn();
      const { container } = render(
        <ConflictModal open onClose={onClose} conflicts={[conflict]} gameId="game-1" />,
      );
      const dialog = container.querySelector('dialog');
      expect(dialog).not.toBeNull();
      const event = new Event('cancel', { cancelable: true });
      fireEvent(dialog!, event);

      expect(event.defaultPrevented).toBe(true);
      expect(onClose).not.toHaveBeenCalled();
    },
  );

  it('allows native cancellation and controlled closing after the pending action settles', () => {
    mocks.isPending = true;
    const onClose = vi.fn();
    const { container, rerender } = render(
      <ConflictModal open onClose={onClose} conflicts={[conflict]} gameId="game-1" />,
    );
    const dialog = container.querySelector('dialog');
    expect(dialog).not.toBeNull();
    const pendingCancel = new Event('cancel', { cancelable: true });
    fireEvent(dialog!, pendingCancel);
    expect(pendingCancel.defaultPrevented).toBe(true);

    mocks.isPending = false;
    rerender(<ConflictModal open onClose={onClose} conflicts={[conflict]} gameId="game-1" />);
    const idleCancel = new Event('cancel', { cancelable: true });
    fireEvent(dialog!, idleCancel);
    expect(idleCancel.defaultPrevented).toBe(false);
    fireEvent(dialog!, new Event('close'));
    expect(onClose).toHaveBeenCalledOnce();
  });

  it('shows conflict kind and actionable evidence for enabled mods', () => {
    render(<ConflictModal open onClose={vi.fn()} conflicts={[conflict]} gameId="game-1" />);

    expect(screen.getByText('E:\\Mods\\ModA')).toBeInTheDocument();
    expect(screen.getByText('E:\\Mods\\ModB')).toBeInTheDocument();
    expect(screen.getAllByText('config.ini · TextureOverrideBody')).toHaveLength(2);
  });

  it('groups runtime hashes that involve the same mod locations', () => {
    const secondHash: ConflictInfo = {
      ...conflict,
      hash: '12345678',
      section_name: 'TextureOverrideHair',
      evidence: conflict.evidence.map((item) => ({
        ...item,
        section_name: 'TextureOverrideHair',
      })),
    };

    render(
      <ConflictModal open onClose={vi.fn()} conflicts={[conflict, secondHash]} gameId="game-1" />,
    );

    expect(screen.getAllByText('scanner:conflict_modal.group_summary')).toHaveLength(2);
    expect(
      screen.getAllByRole('button', {
        name: 'scanner:conflict_modal.keep_enabled:ModA',
        hidden: true,
      }),
    ).toHaveLength(1);
  });

  it('does not preselect or mutate a potential conflict when opened', () => {
    render(<ConflictModal open onClose={vi.fn()} conflicts={[conflict]} gameId="game-1" />);

    expect(
      screen.getByRole('button', {
        name: 'scanner:conflict_modal.apply_next',
        hidden: true,
      }),
    ).toBeDisabled();
    expect(
      screen.getByRole('button', {
        name: 'scanner:conflict_modal.keep_enabled:ModA',
        hidden: true,
      }),
    ).toHaveAttribute('aria-pressed', 'false');
    expect(mocks.bulkToggle).not.toHaveBeenCalled();
    expect(mocks.setIgnoredGroups).not.toHaveBeenCalled();
  });

  it('shows unresolved groups by default and can show ignored groups on demand', () => {
    render(
      <ConflictModal
        open
        onClose={vi.fn()}
        conflicts={[conflict]}
        gameId="game-1"
        ignoredGroupKeys={new Set(['["E:/Mods/ModA","E:/Mods/ModB"]'])}
      />,
    );

    expect(screen.getByText('scanner:conflict_modal.empty_unresolved')).toBeInTheDocument();

    fireEvent.click(
      screen.getByRole('tab', {
        name: 'scanner:conflict_modal.filter_ignored:1',
        hidden: true,
      }),
    );

    expect(screen.getByText('E:\\Mods\\ModA')).toBeInTheDocument();
  });

  it('persists an ignore action for the active group', async () => {
    render(<ConflictModal open onClose={vi.fn()} conflicts={[conflict]} gameId="game-1" />);

    fireEvent.click(
      screen.getByRole('button', {
        name: 'scanner:conflict_modal.ignore_group',
        hidden: true,
      }),
    );

    await waitFor(() => {
      expect(mocks.setIgnoredGroups).toHaveBeenCalledWith({
        gameId: 'game-1',
        modPathGroups: [['E:/Mods/ModA', 'E:/Mods/ModB']],
        ignored: true,
      });
    });
  });

  it('clears uncommitted disable decisions after a group is ignored', async () => {
    render(<ConflictModal open onClose={vi.fn()} conflicts={[conflict]} gameId="game-1" />);

    fireEvent.click(
      screen.getByRole('button', {
        name: 'scanner:conflict_modal.disable_mod:ModB',
        hidden: true,
      }),
    );
    expect(
      screen.getByRole('button', {
        name: 'scanner:conflict_modal.apply_next',
        hidden: true,
      }),
    ).toBeEnabled();

    fireEvent.click(
      screen.getByRole('button', {
        name: 'scanner:conflict_modal.ignore_group',
        hidden: true,
      }),
    );
    await waitFor(() => expect(mocks.setIgnoredGroups).toHaveBeenCalledOnce());

    expect(
      screen.getByRole('button', {
        name: 'scanner:conflict_modal.apply_next',
        hidden: true,
      }),
    ).toBeDisabled();
  });

  it('ignores selected conflict groups through the bulk action', async () => {
    render(<ConflictModal open onClose={vi.fn()} conflicts={[conflict]} gameId="game-1" />);

    fireEvent.click(
      screen.getByRole('checkbox', {
        name: 'scanner:conflict_modal.select_named_group:ModA / ModB',
        hidden: true,
      }),
    );
    fireEvent.click(
      screen.getByRole('button', {
        name: 'scanner:conflict_modal.ignore_selected_short:1',
        hidden: true,
      }),
    );

    await waitFor(() => {
      expect(mocks.setIgnoredGroups).toHaveBeenCalledWith({
        gameId: 'game-1',
        modPathGroups: [['E:/Mods/ModA', 'E:/Mods/ModB']],
        ignored: true,
      });
    });
  });

  it('applies the selected conflict without a separate review', async () => {
    render(<ConflictModal open onClose={vi.fn()} conflicts={[conflict]} gameId="game-1" />);

    fireEvent.click(
      screen.getByRole('button', {
        name: 'scanner:conflict_modal.disable_mod:ModB',
        hidden: true,
      }),
    );
    expect(
      screen.getByRole('button', {
        name: 'scanner:conflict_modal.disable_mod:ModB',
        hidden: true,
      }),
    ).toHaveAttribute('aria-pressed', 'true');

    expect(screen.getByText('scanner:conflict_modal.unsaved_choices')).toBeInTheDocument();
    expect(mocks.bulkToggle).not.toHaveBeenCalled();

    fireEvent.click(
      screen.getByRole('button', {
        name: 'scanner:conflict_modal.apply_next',
        hidden: true,
      }),
    );

    await waitFor(() => {
      expect(mocks.bulkToggle).toHaveBeenCalledWith({
        gameId: 'game-1',
        paths: ['E:/Mods/ModB'],
        enable: false,
      });
    });
  });

  it('keeps a cancelled, unprocessed conflict in the queue', async () => {
    mocks.bulkToggle.mockResolvedValueOnce({
      success: [],
      failures: [],
      path_rewrites: [],
      cancelled: true,
      unprocessed_count: 1,
    });
    mocks.getActiveModConflicts.mockResolvedValueOnce([conflict]);
    render(<ConflictModal open onClose={vi.fn()} conflicts={[conflict]} gameId="game-1" />);
    fireEvent.click(
      screen.getByRole('button', {
        name: 'scanner:conflict_modal.disable_mod:ModB',
        hidden: true,
      }),
    );
    fireEvent.click(
      screen.getByRole('button', { name: 'scanner:conflict_modal.apply_next', hidden: true }),
    );
    expect(await screen.findByText('scanner:conflict_modal.apply_incomplete')).toBeInTheDocument();
    expect(
      screen.getByRole('tab', { name: 'scanner:conflict_modal.filter_resolved:0', hidden: true }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole('button', { name: 'scanner:conflict_modal.apply_next', hidden: true }),
    ).toBeEnabled();
    expect(mocks.getActiveModConflicts).toHaveBeenCalledOnce();
  });

  it('keeps a partially processed group open when the refreshed scan still finds two members', async () => {
    const group = { ...conflict, mod_paths: [...conflict.mod_paths, 'E:/Mods/ModC'] };
    const remaining = { ...group, mod_paths: ['E:/Mods/ModA', 'E:/Mods/ModC'] };
    mocks.bulkToggle.mockResolvedValueOnce({
      success: ['E:/Mods/DISABLED ModB'],
      failures: [],
      cancelled: true,
      unprocessed_count: 1,
      path_rewrites: [{ old_path: 'E:/Mods/ModB', new_path: 'E:/Mods/DISABLED ModB' }],
    });
    mocks.getActiveModConflicts.mockResolvedValueOnce([remaining]);
    const { rerender } = render(
      <ConflictModal open onClose={vi.fn()} conflicts={[group]} gameId="game-1" />,
    );
    fireEvent.click(
      screen.getByRole('button', {
        name: 'scanner:conflict_modal.keep_enabled:ModA',
        hidden: true,
      }),
    );
    fireEvent.click(
      screen.getByRole('button', { name: 'scanner:conflict_modal.apply_next', hidden: true }),
    );
    await screen.findByText('scanner:conflict_modal.apply_incomplete');
    rerender(<ConflictModal open onClose={vi.fn()} conflicts={[remaining]} gameId="game-1" />);
    expect(
      screen.getByRole('tab', { name: 'scanner:conflict_modal.filter_resolved:0', hidden: true }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole('button', { name: 'scanner:conflict_modal.apply_next', hidden: true }),
    ).toBeEnabled();
  });

  it('also completes other groups resolved by the same disabled mod', async () => {
    const shared = { ...conflict, hash: 'shared', mod_paths: ['E:/Mods/ModB', 'E:/Mods/ModC'] };
    mocks.getActiveModConflicts.mockResolvedValueOnce([]);
    render(<ConflictModal open onClose={vi.fn()} conflicts={[conflict, shared]} gameId="game-1" />);
    fireEvent.click(
      screen.getByRole('button', {
        name: 'scanner:conflict_modal.keep_enabled:ModA',
        hidden: true,
      }),
    );
    fireEvent.click(
      screen.getByRole('button', { name: 'scanner:conflict_modal.apply_next', hidden: true }),
    );
    await waitFor(() =>
      expect(
        screen.getByRole('tab', { name: 'scanner:conflict_modal.filter_resolved:2', hidden: true }),
      ).toBeInTheDocument(),
    );
  });

  it('retries a failed conflict refresh without applying the mod twice', async () => {
    mocks.getActiveModConflicts
      .mockRejectedValueOnce(new Error('offline'))
      .mockResolvedValueOnce([]);
    render(<ConflictModal open onClose={vi.fn()} conflicts={[conflict]} gameId="game-1" />);
    fireEvent.click(
      screen.getByRole('button', {
        name: 'scanner:conflict_modal.keep_enabled:ModA',
        hidden: true,
      }),
    );
    fireEvent.click(
      screen.getByRole('button', { name: 'scanner:conflict_modal.apply_next', hidden: true }),
    );
    expect(
      await screen.findByText('scanner:conflict_modal.refresh_failed:Error: offline'),
    ).toBeInTheDocument();
    fireEvent.click(
      screen.getByRole('button', { name: 'scanner:conflict_modal.retry_ignored', hidden: true }),
    );
    await waitFor(() =>
      expect(
        screen.getByRole('tab', { name: 'scanner:conflict_modal.filter_resolved:1', hidden: true }),
      ).toBeInTheDocument(),
    );
    expect(mocks.bulkToggle).toHaveBeenCalledOnce();
  });

  it('advances to the next group after applying the selected group', async () => {
    const nextConflict = { ...conflict, hash: 'next', mod_paths: ['E:/Mods/ModC', 'E:/Mods/ModD'] };
    mocks.getActiveModConflicts.mockResolvedValue([nextConflict]);
    render(
      <ConflictModal open onClose={vi.fn()} conflicts={[conflict, nextConflict]} gameId="game-1" />,
    );
    fireEvent.click(
      screen.getByRole('button', {
        name: 'scanner:conflict_modal.keep_enabled:ModA',
        hidden: true,
      }),
    );
    fireEvent.click(
      screen.getByRole('button', { name: 'scanner:conflict_modal.apply_next', hidden: true }),
    );
    await waitFor(() =>
      expect(
        screen.getByRole('button', {
          name: 'scanner:conflict_modal.keep_enabled:ModC',
          hidden: true,
        }),
      ).toBeInTheDocument(),
    );
    expect(
      screen.queryByRole('button', {
        name: 'scanner:conflict_modal.keep_enabled:ModA',
        hidden: true,
      }),
    ).not.toBeInTheDocument();
  });

  it('moves successfully applied groups into the resolved tab', async () => {
    render(<ConflictModal open onClose={vi.fn()} conflicts={[conflict]} gameId="game-1" />);
    fireEvent.click(
      screen.getByRole('button', {
        name: 'scanner:conflict_modal.keep_enabled:ModA',
        hidden: true,
      }),
    );
    fireEvent.click(
      screen.getByRole('button', { name: 'scanner:conflict_modal.apply_next', hidden: true }),
    );
    await waitFor(() =>
      expect(
        screen.getByRole('tab', { name: 'scanner:conflict_modal.filter_resolved:1', hidden: true }),
      ).toBeInTheDocument(),
    );
    fireEvent.click(
      screen.getByRole('tab', { name: 'scanner:conflict_modal.filter_resolved:1', hidden: true }),
    );
    expect(screen.getByText('scanner:conflict_modal.resolved')).toBeInTheDocument();
    expect(
      screen.queryByRole('button', { name: 'scanner:conflict_modal.apply_next', hidden: true }),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByRole('button', {
        name: 'scanner:conflict_modal.keep_enabled:ModA',
        hidden: true,
      }),
    ).not.toBeInTheDocument();
  });

  it('keeps unapplied choices when the user cancels closing', () => {
    const confirm = vi.spyOn(window, 'confirm').mockReturnValueOnce(false);
    const onClose = vi.fn();
    render(<ConflictModal open onClose={onClose} conflicts={[conflict]} gameId="game-1" />);
    fireEvent.click(
      screen.getByRole('button', {
        name: 'scanner:conflict_modal.disable_mod:ModB',
        hidden: true,
      }),
    );
    fireEvent.click(
      screen.getAllByRole('button', { name: 'common:actions.close', hidden: true })[0],
    );
    expect(confirm).toHaveBeenCalledOnce();
    expect(onClose).not.toHaveBeenCalled();
    expect(screen.getByText('scanner:conflict_modal.unsaved_choices')).toBeInTheDocument();
    confirm.mockRestore();
  });

  it('retries only paths that failed in a partial application', async () => {
    const group = { ...conflict, mod_paths: [...conflict.mod_paths, 'E:/Mods/ModC'] };
    mocks.bulkToggle.mockResolvedValueOnce({
      success: ['E:/Mods/DISABLED ModB'],
      failures: [{ path: 'E:/Mods/ModC', error: 'File is locked' }],
      path_rewrites: [{ old_path: 'E:/Mods/ModB', new_path: 'E:/Mods/DISABLED ModB' }],
      cancelled: false,
      unprocessed_count: 0,
    });
    mocks.bulkToggle.mockResolvedValueOnce({
      success: ['E:/Mods/DISABLED ModC'],
      failures: [],
      path_rewrites: [{ old_path: 'E:/Mods/ModC', new_path: 'E:/Mods/DISABLED ModC' }],
      cancelled: false,
      unprocessed_count: 0,
    });
    mocks.getActiveModConflicts.mockResolvedValueOnce([group]).mockResolvedValueOnce([]);
    render(<ConflictModal open onClose={vi.fn()} conflicts={[group]} gameId="game-1" />);
    fireEvent.click(
      screen.getByRole('button', {
        name: 'scanner:conflict_modal.keep_enabled:ModA',
        hidden: true,
      }),
    );
    fireEvent.click(
      screen.getByRole('button', { name: 'scanner:conflict_modal.apply_next', hidden: true }),
    );
    await screen.findByText('File is locked');
    fireEvent.click(
      screen.getByRole('button', { name: 'scanner:conflict_modal.apply_next', hidden: true }),
    );
    await waitFor(() =>
      expect(mocks.bulkToggle).toHaveBeenLastCalledWith({
        gameId: 'game-1',
        paths: ['E:/Mods/ModC'],
        enable: false,
      }),
    );
  });

  it('keeps failed paths selected and visible for retry after partial failure', async () => {
    mocks.bulkToggle.mockResolvedValue({
      success: [],
      failures: [{ path: 'E:/Mods/ModB', error: 'File is locked' }],
      collection_impact: {
        affected_collection_count: 0,
        affected_collection_names: [],
        rewritten_paths: [],
        missing_paths: [],
      },
      path_rewrites: [],
    });
    mocks.getActiveModConflicts.mockResolvedValueOnce([conflict]);
    render(<ConflictModal open onClose={vi.fn()} conflicts={[conflict]} gameId="game-1" />);

    fireEvent.click(
      screen.getByRole('button', {
        name: 'scanner:conflict_modal.disable_mod:ModB',
        hidden: true,
      }),
    );
    fireEvent.click(
      screen.getByRole('button', {
        name: 'scanner:conflict_modal.apply_next',
        hidden: true,
      }),
    );

    await waitFor(() => {
      expect(mocks.bulkToggle).toHaveBeenCalledWith({
        gameId: 'game-1',
        paths: ['E:/Mods/ModB'],
        enable: false,
      });
    });
    await waitFor(() => expect(screen.getByText('File is locked')).toBeInTheDocument());
    expect(
      screen.getByRole('button', {
        name: 'scanner:conflict_modal.disable_mod:ModB',
        hidden: true,
      }),
    ).toHaveAttribute('aria-pressed', 'true');
  });

  it('opens a participating mod folder without changing decisions', () => {
    render(<ConflictModal open onClose={vi.fn()} conflicts={[conflict]} gameId="game-1" />);

    fireEvent.click(
      screen.getByRole('button', {
        name: 'scanner:conflict_modal.open_folder:ModA',
        hidden: true,
      }),
    );

    expect(mocks.openInExplorer).toHaveBeenCalledWith('game-1', 'E:/Mods/ModA');
    expect(mocks.bulkToggle).not.toHaveBeenCalled();
  });

  it('clears stale decisions when the dialog is closed externally and reopened', () => {
    const { rerender } = render(
      <ConflictModal open onClose={vi.fn()} conflicts={[conflict]} gameId="game-1" />,
    );
    fireEvent.click(
      screen.getByRole('button', {
        name: 'scanner:conflict_modal.disable_mod:ModB',
        hidden: true,
      }),
    );
    expect(
      screen.getByRole('button', {
        name: 'scanner:conflict_modal.apply_next',
        hidden: true,
      }),
    ).toBeEnabled();

    rerender(
      <ConflictModal open={false} onClose={vi.fn()} conflicts={[conflict]} gameId="game-1" />,
    );
    rerender(<ConflictModal open onClose={vi.fn()} conflicts={[conflict]} gameId="game-1" />);

    expect(
      screen.getByRole('button', {
        name: 'scanner:conflict_modal.apply_next',
        hidden: true,
      }),
    ).toBeDisabled();
  });

  it('keeps the action available and shows an actionable command error', async () => {
    mocks.bulkToggle.mockRejectedValue(new Error('Command failed'));
    render(<ConflictModal open onClose={vi.fn()} conflicts={[conflict]} gameId="game-1" />);
    fireEvent.click(
      screen.getByRole('button', {
        name: 'scanner:conflict_modal.keep_enabled:ModA',
        hidden: true,
      }),
    );
    fireEvent.click(
      screen.getByRole('button', {
        name: 'scanner:conflict_modal.apply_next',
        hidden: true,
      }),
    );

    expect(
      await screen.findByText('scanner:conflict_modal.submit_failed:Error: Command failed'),
    ).toBeInTheDocument();
    expect(
      screen.getByRole('button', {
        name: 'scanner:conflict_modal.apply_next',
        hidden: true,
      }),
    ).toBeEnabled();
  });

  it('renders mod thumbnails and toggles a conflicting mod off directly via its switch', async () => {
    render(<ConflictModal open onClose={vi.fn()} conflicts={[conflict]} gameId="game-1" />);

    const thumbnails = screen.getAllByTestId('mod-thumbnail');
    expect(thumbnails).toHaveLength(2);
    expect(thumbnails.map((node) => node.getAttribute('data-folder-path'))).toEqual([
      'E:/Mods/ModA',
      'E:/Mods/ModB',
    ]);

    const modBSwitch = screen.getByRole('switch', {
      name: 'scanner:conflict_modal.toggle_mod_active:ModB',
      hidden: true,
    });
    expect(modBSwitch).toBeChecked();

    fireEvent.click(modBSwitch);

    await waitFor(() => {
      expect(mocks.bulkToggle).toHaveBeenCalledWith({
        gameId: 'game-1',
        paths: ['E:/Mods/ModB'],
        enable: false,
      });
    });
  });

  it('focuses the matching conflict group when opened with focusModPath', () => {
    const secondConflict: ConflictInfo = {
      ...conflict,
      hash: '99887766',
      mod_paths: ['E:/Mods/ModC', 'E:/Mods/ModD'],
      evidence: [],
    };

    render(
      <ConflictModal
        open
        onClose={vi.fn()}
        conflicts={[conflict, secondConflict]}
        gameId="game-1"
        focusModPath={'E:\\Mods\\ModD'}
      />,
    );

    expect(screen.getByText('scanner:conflict_modal.inspecting_mod:ModD')).toBeInTheDocument();
    expect(screen.getByText('E:\\Mods\\ModC')).toBeInTheDocument();
    expect(screen.getByText('E:\\Mods\\ModD')).toBeInTheDocument();
  });
});
