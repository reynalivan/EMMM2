import { useEffect } from 'react';
import { useDedupReport, useStartDedupScan } from '@/features/scanner/hooks/useDedup';
import { useDedupScanStore } from '@/features/scanner/stores/useDedupScanStore';
import { isDemoMode } from '@/shared/lib/appMode';
import { useAppStore } from '@/app/store';

type StorageEstimateStatus = 'checking' | 'ready' | 'failed';

const attemptedEstimates = new Set<string>();
const failedEstimates = new Set<string>();

export function useStorageEstimate(gameId: string | null, modsRoot: string | undefined) {
  const activation = useAppStore((state) =>
    gameId ? state.gameActivationByGame[gameId] : undefined,
  );
  const report = useDedupReport(gameId ?? '');
  const { mutate: startScan } = useStartDedupScan();
  const scanGameId = useDedupScanStore((state) => state.gameId);
  const scanIsRunning = useDedupScanStore((state) => state.progress.isScanning);
  const scanError = useDedupScanStore((state) => state.progress.error);
  const scanKey = gameId && modsRoot ? `${gameId}\0${modsRoot}` : '';
  const gameIsReady = activation?.phase === 'ready';
  const gameActivationFailed =
    activation?.phase === 'failed' ||
    activation?.phase === 'source_unavailable' ||
    (gameIsReady && !modsRoot?.trim());

  useEffect(() => {
    if (
      isDemoMode ||
      !gameId ||
      !modsRoot?.trim() ||
      !gameIsReady ||
      report.isLoading ||
      report.isError ||
      report.data !== null
    ) {
      return;
    }

    if (scanIsRunning) {
      if (scanGameId === gameId) attemptedEstimates.add(scanKey);
      return;
    }

    if (attemptedEstimates.has(scanKey)) return;
    attemptedEstimates.add(scanKey);

    startScan(
      {
        gameId,
        modsRoot,
        silent: true,
        onEvent: (event) => {
          if (event.event === 'failed' || event.event === 'cancelled') {
            failedEstimates.add(scanKey);
          }
        },
      },
      { onError: () => failedEstimates.add(scanKey) },
    );
  }, [
    gameId,
    gameIsReady,
    modsRoot,
    report.data,
    report.isError,
    report.isLoading,
    scanKey,
    scanGameId,
    scanIsRunning,
    startScan,
  ]);

  let status: StorageEstimateStatus = 'checking';
  if (isDemoMode || report.data) {
    status = 'ready';
  } else if (
    gameActivationFailed ||
    report.isError ||
    failedEstimates.has(scanKey) ||
    (scanGameId === gameId && !scanIsRunning && Boolean(scanError))
  ) {
    status = 'failed';
  }

  return status;
}
