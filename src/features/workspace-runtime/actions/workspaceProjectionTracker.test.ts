import { describe, expect, it, vi } from 'vitest';
import {
  WorkspaceProjectionTracker,
  WorkspaceRootEpochChangedError,
} from './workspaceProjectionTracker';

describe('WorkspaceProjectionTracker', () => {
  it('notifies epochListeners only once when observeEpoch detects an epoch change during poll', async () => {
    let snapshotCalls = 0;
    const tracker = new WorkspaceProjectionTracker(
      async (gameId) => {
        snapshotCalls += 1;
        return {
          game_id: gameId,
          source_epoch: snapshotCalls === 1 ? 'epoch-1' : 'epoch-2',
          projected_revision: 0,
        };
      },
      () => true,
    );
    const listener = vi.fn();
    tracker.onEpochChange(listener);

    await tracker.prime('game-1');
    await expect(tracker.wait('game-1', 1, 'epoch-1')).rejects.toBeInstanceOf(
      WorkspaceRootEpochChangedError,
    );

    expect(listener).toHaveBeenCalledTimes(1);
    expect(listener).toHaveBeenCalledWith('game-1', 'epoch-2');
  });

  it('notifies epochListeners once when polling sees a mismatched epoch without a prior observed epoch', async () => {
    const tracker = new WorkspaceProjectionTracker(
      async (gameId) => ({
        game_id: gameId,
        source_epoch: 'epoch-2',
        projected_revision: 0,
      }),
      () => true,
    );
    const listener = vi.fn();
    tracker.onEpochChange(listener);

    await expect(tracker.wait('game-1', 1, 'epoch-1')).rejects.toBeInstanceOf(
      WorkspaceRootEpochChangedError,
    );

    expect(listener).toHaveBeenCalledTimes(1);
    expect(listener).toHaveBeenCalledWith('game-1', 'epoch-2');
  });
});
