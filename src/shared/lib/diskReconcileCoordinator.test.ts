import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { DiskReconcileResult } from '@/shared/api/tauri/bindings';
import {
  resetDiskReconcileCoordinatorForTests,
  runCoordinatedDiskReconcile,
  shouldSuppressWatcherErrorRefresh,
} from './diskReconcileCoordinator';

const reconcileMock = vi.fn();

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    reconcileDiskStateCmd: (...args: unknown[]) => reconcileMock(...args),
  },
}));

function makeResult(gameId: string, revision: number): DiskReconcileResult {
  return {
    game_id: gameId,
    reason: 'ManualRepair',
    status: 'Applied',
    reconcile_revision: revision,
  } as unknown as DiskReconcileResult;
}

describe('diskReconcileCoordinator', () => {
  beforeEach(() => {
    reconcileMock.mockReset();
    resetDiskReconcileCoordinatorForTests();
  });

  it('coalesces overlapping reconcile requests for the same game into one trailing run', async () => {
    let resolveFirst!: (value: DiskReconcileResult) => void;
    const firstPromise = new Promise<DiskReconcileResult>((resolve) => {
      resolveFirst = resolve;
    });

    reconcileMock.mockReturnValueOnce(firstPromise).mockResolvedValueOnce(makeResult('g1', 2));

    const p1 = runCoordinatedDiskReconcile({
      gameId: 'g1',
      reason: 'WatcherBatch',
      scopePaths: ['CharA'],
      forceFull: false,
    });
    const p2 = runCoordinatedDiskReconcile({
      gameId: 'g1',
      reason: 'WatcherBatch',
      scopePaths: ['CharB'],
      forceFull: false,
    });
    const p3 = runCoordinatedDiskReconcile({
      gameId: 'g1',
      reason: 'ManualRepair',
      scopePaths: null,
      forceFull: true,
    });

    expect(reconcileMock).toHaveBeenCalledTimes(1);
    resolveFirst(makeResult('g1', 1));

    const [r1, r2, r3] = await Promise.all([p1, p2, p3]);
    expect(r1.reconcile_revision).toBe(1);
    expect(r2.reconcile_revision).toBe(2);
    expect(r3.reconcile_revision).toBe(2);
    expect(reconcileMock).toHaveBeenCalledTimes(2);
    expect(reconcileMock).toHaveBeenNthCalledWith(2, 'g1', 'ManualRepair', null, true);
  });

  it('suppresses duplicate watcher-error fallback refreshes within cooldown or while in-flight', async () => {
    expect(shouldSuppressWatcherErrorRefresh('g1', 10_000)).toBe(false);
    expect(shouldSuppressWatcherErrorRefresh('g1', 11_000)).toBe(true);
    expect(shouldSuppressWatcherErrorRefresh('g1', 13_500)).toBe(false);
  });
});
