import { useDedupScanStore } from '@/features/scanner';
import { isDemoMode } from '@/shared/lib/appMode';
import { useAppStore } from '@/app/store';

type StorageEstimateStatus = 'checking' | 'ready' | 'failed';

/**
 * Lightweight Dashboard storage estimate status.
 * Uses cached `duplicate_waste_bytes` from `getDashboardStats` (O(1)) instead of
 * deserializing all `dedup_groups` JSON rows or auto-starting a full disk scan on boot.
 */
export function useStorageEstimate(
  gameId: string | null,
  modsRoot: string | undefined,
  duplicateWasteBytes = 0,
): StorageEstimateStatus {
  const activation = useAppStore((state) =>
    gameId ? state.gameActivationByGame[gameId] : undefined,
  );
  const scanGameId = useDedupScanStore((state) => state.gameId);
  const scanIsRunning = useDedupScanStore((state) => state.progress.isScanning);
  const scanError = useDedupScanStore((state) => state.progress.error);
  const gameIsReady = activation?.phase === 'ready';
  const gameActivationFailed =
    activation?.phase === 'failed' ||
    activation?.phase === 'source_unavailable' ||
    (gameIsReady && !modsRoot?.trim());

  if (isDemoMode || duplicateWasteBytes > 0) {
    return 'ready';
  }
  if (scanGameId === gameId && scanIsRunning) {
    return 'checking';
  }
  if (gameActivationFailed || (scanGameId === gameId && !scanIsRunning && Boolean(scanError))) {
    return 'failed';
  }
  if (gameIsReady) {
    return 'ready';
  }
  return 'checking';
}
