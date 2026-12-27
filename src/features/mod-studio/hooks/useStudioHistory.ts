import { useCallback, useLayoutEffect, useRef, useState } from 'react';
import { toast } from '@/shared/ui/toast';

const MAX_HISTORY_STEPS = 20;
const DEFAULT_BURST_MS = 350;

export interface HistoryStepResult {
  applied: boolean;
  isClean: boolean;
}

export function useStudioHistory<T>(
  captureSnapshot: () => T,
  applySnapshot: (snap: T) => void,
  t: (key: string, params?: Record<string, unknown>) => string,
) {
  const captureRef = useRef(captureSnapshot);
  const applyRef = useRef(applySnapshot);
  const tRef = useRef(t);
  useLayoutEffect(() => {
    captureRef.current = captureSnapshot;
    applyRef.current = applySnapshot;
    tRef.current = t;
  }, [applySnapshot, captureSnapshot, t]);

  const pastRef = useRef<T[]>([]);
  const futureRef = useRef<T[]>([]);
  const cleanDepthRef = useRef<number | null>(0);
  const lastBurstAtRef = useRef<number>(0);
  const lastBurstKeyRef = useRef<string | null>(null);
  const slotsRef = useRef<{ A: T | null; B: T | null }>({ A: null, B: null });

  const [canUndo, setCanUndo] = useState(false);
  const [canRedo, setCanRedo] = useState(false);
  const [snapshotA, setSnapshotA] = useState<T | null>(null);
  const [snapshotB, setSnapshotB] = useState<T | null>(null);
  const [slotSummaries, setSlotSummaries] = useState<{ A: string | null; B: string | null }>({
    A: null,
    B: null,
  });
  const [activeSlot, setActiveSlot] = useState<'A' | 'B' | null>(null);

  const syncFlags = useCallback(() => {
    setCanUndo(pastRef.current.length > 0);
    setCanRedo(futureRef.current.length > 0);
  }, []);

  const pushSnapshotInternal = useCallback(
    (snap: T) => {
      if (cleanDepthRef.current !== null && pastRef.current.length < cleanDepthRef.current) {
        cleanDepthRef.current = null;
      }
      const nextPast = [...pastRef.current, snap];
      if (nextPast.length > MAX_HISTORY_STEPS) {
        const overflow = nextPast.length - MAX_HISTORY_STEPS;
        nextPast.splice(0, overflow);
        if (cleanDepthRef.current !== null) {
          cleanDepthRef.current =
            cleanDepthRef.current >= overflow ? cleanDepthRef.current - overflow : null;
        }
      }
      pastRef.current = nextPast;
      futureRef.current = [];
      setActiveSlot(null);
      syncFlags();
    },
    [syncFlags],
  );

  const pushUndo = useCallback(() => {
    lastBurstAtRef.current = 0;
    lastBurstKeyRef.current = null;
    pushSnapshotInternal(captureRef.current());
  }, [pushSnapshotInternal]);

  const recordBurst = useCallback(
    (burstKey = '', burstMs = DEFAULT_BURST_MS) => {
      const now = Date.now();
      if (
        lastBurstAtRef.current > 0 &&
        lastBurstKeyRef.current === burstKey &&
        now - lastBurstAtRef.current < burstMs
      ) {
        lastBurstAtRef.current = now;
        return;
      }
      lastBurstAtRef.current = now;
      lastBurstKeyRef.current = burstKey;
      pushSnapshotInternal(captureRef.current());
    },
    [pushSnapshotInternal],
  );

  const handleUndo = useCallback((): HistoryStepResult => {
    if (pastRef.current.length === 0) {
      return {
        applied: false,
        isClean: cleanDepthRef.current !== null && pastRef.current.length === cleanDepthRef.current,
      };
    }
    lastBurstAtRef.current = 0;
    lastBurstKeyRef.current = null;
    const prevSnap = pastRef.current[pastRef.current.length - 1]!;
    const currentSnap = captureRef.current();
    pastRef.current = pastRef.current.slice(0, -1);
    futureRef.current = [currentSnap, ...futureRef.current.slice(0, MAX_HISTORY_STEPS - 1)];
    applyRef.current(prevSnap);
    setActiveSlot(null);
    syncFlags();
    return {
      applied: true,
      isClean: cleanDepthRef.current !== null && pastRef.current.length === cleanDepthRef.current,
    };
  }, [syncFlags]);

  const handleRedo = useCallback((): HistoryStepResult => {
    if (futureRef.current.length === 0) {
      return {
        applied: false,
        isClean: cleanDepthRef.current !== null && pastRef.current.length === cleanDepthRef.current,
      };
    }
    lastBurstAtRef.current = 0;
    lastBurstKeyRef.current = null;
    const nextSnap = futureRef.current[0]!;
    const currentSnap = captureRef.current();
    futureRef.current = futureRef.current.slice(1);
    pastRef.current = [...pastRef.current.slice(-(MAX_HISTORY_STEPS - 1)), currentSnap];
    applyRef.current(nextSnap);
    setActiveSlot(null);
    syncFlags();
    return {
      applied: true,
      isClean: cleanDepthRef.current !== null && pastRef.current.length === cleanDepthRef.current,
    };
  }, [syncFlags]);

  const handleSaveSlot = useCallback((slot: 'A' | 'B', summary?: string | null) => {
    const snap = captureRef.current();
    slotsRef.current = { ...slotsRef.current, [slot]: snap };
    if (slot === 'A') setSnapshotA(snap);
    else setSnapshotB(snap);
    if (summary !== undefined) {
      setSlotSummaries((prev) => ({ ...prev, [slot]: summary }));
    }
    setActiveSlot(slot);
    toast.success(tRef.current('glossy_skin.snapshot_saved', { slot }));
  }, []);

  const handleLoadSlot = useCallback(
    (slot: 'A' | 'B'): boolean => {
      const target = slotsRef.current[slot];
      if (!target) return false;
      pushUndo();
      applyRef.current(target);
      setActiveSlot(slot);
      return true;
    },
    [pushUndo],
  );

  const markClean = useCallback(() => {
    cleanDepthRef.current = pastRef.current.length;
    lastBurstAtRef.current = 0;
    lastBurstKeyRef.current = null;
  }, []);

  const clearHistory = useCallback(() => {
    pastRef.current = [];
    futureRef.current = [];
    cleanDepthRef.current = 0;
    lastBurstAtRef.current = 0;
    lastBurstKeyRef.current = null;
    setActiveSlot(null);
    syncFlags();
  }, [syncFlags]);

  const resetAll = useCallback(() => {
    clearHistory();
    slotsRef.current = { A: null, B: null };
    setSnapshotA(null);
    setSnapshotB(null);
    setSlotSummaries({ A: null, B: null });
  }, [clearHistory]);

  return {
    pushUndo,
    recordBurst,
    canUndo,
    canRedo,
    handleUndo,
    handleRedo,
    snapshotA,
    snapshotB,
    slotSummaries,
    activeSlot,
    handleSaveSlot,
    handleLoadSlot,
    markClean,
    clearHistory,
    resetAll,
  };
}
