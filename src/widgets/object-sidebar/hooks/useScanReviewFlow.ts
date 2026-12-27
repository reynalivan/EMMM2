import { useCallback, useEffect, useRef, useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { useActiveGame } from '@/entities/game';
import { requestDiskReconcile } from '@/features/file-watcher';
import { openObjectClassificationWizard } from '@/features/import-batches';

export function useScanReviewFlow(objectIds: string[]) {
  const { activeGame } = useActiveGame();
  const activeGameRef = useRef(activeGame);
  useEffect(() => {
    activeGameRef.current = activeGame;
  }, [activeGame]);
  const queryClient = useQueryClient();
  const [isSyncing, setIsSyncing] = useState(false);
  const isSyncingRef = useRef(false);

  const handleSync = useCallback(() => {
    if (!activeGame || objectIds.length === 0) return;
    openObjectClassificationWizard({ gameId: activeGame.id, objectIds });
  }, [activeGame, objectIds]);

  const handleBackgroundSync = useCallback(async () => {
    const targetGame = activeGameRef.current;
    if (!targetGame || isSyncingRef.current) return;
    isSyncingRef.current = true;
    setIsSyncing(true);
    try {
      await requestDiskReconcile({
        gameId: targetGame.id,
        reason: 'ManualRepair',
        scopePaths: null,
        forceFull: true,
        queryClient,
        activeGame: targetGame,
      });
    } catch (error) {
      console.error('Background index repair failed:', error);
    } finally {
      isSyncingRef.current = false;
      setIsSyncing(false);
    }
  }, [queryClient]);

  return {
    isSyncing,
    handleSync,
    handleBackgroundSync,
  };
}
