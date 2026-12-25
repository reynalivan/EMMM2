import { useCallback, useState } from 'react';
import { toast } from '@/shared/ui/toast';

const MAX_HISTORY_STEPS = 20;

export function useStudioHistory<T>(
  captureSnapshot: () => T,
  applySnapshot: (snap: T) => void,
  t: (key: string, params?: Record<string, unknown>) => string,
) {
  const [historyPast, setHistoryPast] = useState<T[]>([]);
  const [historyFuture, setHistoryFuture] = useState<T[]>([]);
  const [snapshotA, setSnapshotA] = useState<T | null>(null);
  const [snapshotB, setSnapshotB] = useState<T | null>(null);
  const [activeSlot, setActiveSlot] = useState<'A' | 'B' | null>(null);

  const pushUndo = useCallback(() => {
    const snap = captureSnapshot();
    setHistoryPast((prev) => [...prev.slice(-(MAX_HISTORY_STEPS - 1)), snap]);
    setHistoryFuture([]);
    setActiveSlot(null);
  }, [captureSnapshot]);

  const handleUndo = () => {
    if (historyPast.length === 0) return;
    const prevSnap = historyPast[historyPast.length - 1]!;
    const currentSnap = captureSnapshot();
    setHistoryFuture((f) => [currentSnap, ...f.slice(0, MAX_HISTORY_STEPS - 1)]);
    setHistoryPast((p) => p.slice(0, -1));
    applySnapshot(prevSnap);
    setActiveSlot(null);
  };

  const handleRedo = () => {
    if (historyFuture.length === 0) return;
    const nextSnap = historyFuture[0]!;
    const currentSnap = captureSnapshot();
    setHistoryPast((p) => [...p.slice(-(MAX_HISTORY_STEPS - 1)), currentSnap]);
    setHistoryFuture((f) => f.slice(1));
    applySnapshot(nextSnap);
    setActiveSlot(null);
  };

  const handleSaveSlot = (slot: 'A' | 'B') => {
    const snap = captureSnapshot();
    if (slot === 'A') setSnapshotA(snap);
    else setSnapshotB(snap);
    setActiveSlot(slot);
    toast.success(t('glossy_skin.snapshot_saved', { slot }));
  };

  const handleLoadSlot = (slot: 'A' | 'B') => {
    const target = slot === 'A' ? snapshotA : snapshotB;
    if (!target) return;
    pushUndo();
    applySnapshot(target);
    setActiveSlot(slot);
  };

  return {
    pushUndo,
    canUndo: historyPast.length > 0,
    canRedo: historyFuture.length > 0,
    handleUndo,
    handleRedo,
    snapshotA,
    snapshotB,
    activeSlot,
    handleSaveSlot,
    handleLoadSlot,
  };
}
