import { useCallback, useEffect, useState } from 'react';
import { commands, type DailySnapshotSummaryDto } from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';

interface UseDailySnapshotRecoveryOptions {
  loadPendingOnMount?: boolean;
  onError?: (message: string) => void;
}

/**
 * Shared state and IPC actions for daily compressed database/settings snapshots.
 * Safe to use both inside Settings and above router/provider crash boundaries.
 */
export function useDailySnapshotRecovery({
  loadPendingOnMount = false,
  onError,
}: UseDailySnapshotRecoveryOptions = {}) {
  const [snapshots, setSnapshots] = useState<DailySnapshotSummaryDto[] | null>(null);
  const [isLoadingSnapshots, setIsLoadingSnapshots] = useState(false);
  const [restoringFilename, setRestoringFilename] = useState<string | null>(null);
  const [pendingRestoreFile, setPendingRestoreFile] = useState<string | null>(null);

  useEffect(() => {
    if (!loadPendingOnMount || typeof commands.getPendingDailySnapshotRestoreCmd !== 'function') {
      return;
    }
    let active = true;
    void commands
      .getPendingDailySnapshotRestoreCmd()
      .then((file) => {
        if (active) setPendingRestoreFile(file);
      })
      .catch((error) => {
        console.warn('Failed to check pending daily snapshot restore:', error);
      });
    return () => {
      active = false;
    };
  }, [loadPendingOnMount]);

  const loadSnapshots = useCallback(async (): Promise<DailySnapshotSummaryDto[] | null> => {
    setIsLoadingSnapshots(true);
    try {
      const list = await commands.listDailySnapshotsCmd();
      setSnapshots(list);
      return list;
    } catch (error) {
      onError?.(formatAppError(error));
      return null;
    } finally {
      setIsLoadingSnapshots(false);
    }
  }, [onError]);

  const restoreSnapshot = useCallback(
    async (filename: string): Promise<boolean> => {
      setRestoringFilename(filename);
      try {
        await commands.restoreDailySnapshotCmd(filename);
        return true;
      } catch (error) {
        onError?.(formatAppError(error));
        return false;
      } finally {
        setRestoringFilename(null);
      }
    },
    [onError],
  );

  const scheduleRestore = useCallback(
    async (filename: string): Promise<string | null> => {
      setRestoringFilename(filename);
      try {
        const scheduled = await commands.scheduleDailySnapshotRestoreCmd(filename);
        setPendingRestoreFile(scheduled);
        return scheduled;
      } catch (error) {
        onError?.(formatAppError(error));
        return null;
      } finally {
        setRestoringFilename(null);
      }
    },
    [onError],
  );

  const cancelScheduledRestore = useCallback(async (): Promise<boolean> => {
    setRestoringFilename('__cancel__');
    try {
      await commands.cancelPendingDailySnapshotRestoreCmd();
      setPendingRestoreFile(null);
      return true;
    } catch (error) {
      onError?.(formatAppError(error));
      return false;
    } finally {
      setRestoringFilename(null);
    }
  }, [onError]);

  return {
    snapshots,
    isLoadingSnapshots,
    restoringFilename,
    pendingRestoreFile,
    loadSnapshots,
    restoreSnapshot,
    scheduleRestore,
    cancelScheduledRestore,
  };
}
