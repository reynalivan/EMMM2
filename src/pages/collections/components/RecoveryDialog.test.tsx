import { fireEvent, render, screen, waitFor } from '../../../tests/testing/test-utils';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { RecoveryDialog } from './RecoveryDialog';

const resolveRecoveryTaskMock = vi.fn();
const appStartupCheckMock = vi.fn();
const toastSuccessMock = vi.fn();
const toastErrorMock = vi.fn();
const toastWithActionMock = vi.fn();
const openFolderConflictsForGameMock = vi.fn();

vi.mock('@tanstack/react-query', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@tanstack/react-query')>();
  return {
    ...actual,
    useMutation: ({ mutationFn }: { mutationFn: (variables: unknown) => Promise<unknown> }) => ({
      mutate: mutationFn,
      mutateAsync: mutationFn,
      isPending: false,
    }),
  };
});

vi.mock('../../../shared/api/tauri/bindings', () => ({
  sparse: (value: unknown) => value,
  commands: {
    resolveRecoveryTask: (...args: unknown[]) => resolveRecoveryTaskMock(...args),
    appStartupCheck: () => appStartupCheckMock(),
  },
}));

vi.mock('@/shared/ui/toast', () => ({
  toast: {
    success: (...args: unknown[]) => toastSuccessMock(...args),
    error: (...args: unknown[]) => toastErrorMock(...args),
    withAction: (...args: unknown[]) => toastWithActionMock(...args),
  },
}));

vi.mock('@/features/workspace-runtime', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/features/workspace-runtime')>();
  return {
    ...actual,
    openFolderConflictsForGame: (...args: unknown[]) => openFolderConflictsForGameMock(...args),
  };
});

describe('RecoveryDialog', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    resolveRecoveryTaskMock.mockResolvedValue(undefined);
    appStartupCheckMock.mockResolvedValue([]);
  });

  it('resolves rollback through the structured recovery command', async () => {
    const onResolved = vi.fn();

    render(
      <RecoveryDialog
        tasks={[
          {
            id: 'task-1',
            game_id: 'game-1',
            task_type: 'apply_collection',
            status: 'PENDING',
            target_id: 'collection-1',
            rollback_collection_id: null,
            rollback_active_collection_id: null,
            final_active_collection_id: null,
            created_at: '2026-03-29 10:00:00',
            updated_at: '2026-03-29 10:00:00',
          },
        ]}
        onResolved={onResolved}
      />,
    );

    fireEvent.click(screen.getByRole('button', { name: 'Undo changes' }));

    await waitFor(() => {
      expect(resolveRecoveryTaskMock).toHaveBeenCalledWith('task-1', 'ROLLBACK');
    });

    expect(onResolved).toHaveBeenCalledWith([]);
    expect(toastSuccessMock).toHaveBeenCalled();
  });

  it('allows closing the dialog via the close button', () => {
    const onClose = vi.fn();

    render(
      <RecoveryDialog
        tasks={[
          {
            id: 'task-1',
            game_id: 'game-1',
            task_type: 'apply_collection',
            status: 'PENDING',
            target_id: 'collection-1',
            rollback_collection_id: null,
            rollback_active_collection_id: null,
            final_active_collection_id: null,
            created_at: '2026-03-29 10:00:00',
            updated_at: '2026-03-29 10:00:00',
          },
        ]}
        onResolved={vi.fn()}
        onClose={onClose}
      />,
    );

    fireEvent.click(screen.getByRole('button', { name: 'Close' }));
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('offers a direct Resolve button when recovery fails due to folder conflicts', async () => {
    const onClose = vi.fn();
    resolveRecoveryTaskMock.mockRejectedValueOnce({
      type: 'Io',
      payload: 'Resolve folder name conflicts affecting this mod before modifying it',
    });

    render(
      <RecoveryDialog
        tasks={[
          {
            id: 'task-1',
            game_id: 'game-1',
            task_type: 'apply_collection',
            status: 'PENDING',
            target_id: 'collection-1',
            rollback_collection_id: null,
            rollback_active_collection_id: null,
            final_active_collection_id: null,
            created_at: '2026-03-29 10:00:00',
            updated_at: '2026-03-29 10:00:00',
          },
        ]}
        onResolved={vi.fn()}
        onClose={onClose}
      />,
    );

    fireEvent.click(screen.getByRole('button', { name: 'Finish now' }));

    const resolveBtn = await screen.findByRole('button', { name: 'Resolve' });
    fireEvent.click(resolveBtn);

    expect(onClose).toHaveBeenCalledTimes(1);
    expect(openFolderConflictsForGameMock).toHaveBeenCalledWith('game-1');
  });

  it('preserves remaining tasks when appStartupCheck fails after resolving a task', async () => {
    const onResolved = vi.fn();
    appStartupCheckMock.mockRejectedValueOnce(new Error('db busy'));
    const task1 = {
      id: 'task-1',
      game_id: 'game-1',
      task_type: 'apply_collection',
      status: 'PENDING' as const,
      target_id: 'collection-1',
      rollback_collection_id: null,
      rollback_active_collection_id: null,
      final_active_collection_id: null,
      created_at: '2026-03-29 10:00:00',
      updated_at: '2026-03-29 10:00:00',
    };
    const task2 = {
      ...task1,
      id: 'task-2',
      target_id: 'collection-2',
    };

    render(<RecoveryDialog tasks={[task1, task2]} onResolved={onResolved} />);

    fireEvent.click(screen.getByRole('button', { name: 'Undo changes' }));

    await waitFor(() => {
      expect(resolveRecoveryTaskMock).toHaveBeenCalledWith('task-1', 'ROLLBACK');
    });

    expect(onResolved).toHaveBeenCalledWith([task2]);
    expect(toastErrorMock).toHaveBeenCalled();
  });
});
