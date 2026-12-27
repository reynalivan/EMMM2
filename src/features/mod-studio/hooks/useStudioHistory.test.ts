import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { useStudioHistory } from './useStudioHistory';

vi.mock('@/shared/ui/toast', () => ({
  toast: {
    success: vi.fn(),
    error: vi.fn(),
    info: vi.fn(),
  },
}));

interface TestSnapshot {
  studio: { level: string; tan: number };
  body: { chest: number };
}

const tMock = (key: string, params?: Record<string, unknown>) =>
  params ? `${key}:${JSON.stringify(params)}` : key;

describe('useStudioHistory', () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it('tracks unified studio + body undo/redo, clean baseline, and Snapshot A/B atomically', () => {
    let state: TestSnapshot = { studio: { level: 'level_3', tan: 0 }, body: { chest: 0 } };
    const capture = () => ({ studio: { ...state.studio }, body: { ...state.body } });
    const apply = (snap: TestSnapshot) => {
      state = { studio: { ...snap.studio }, body: { ...snap.body } };
    };

    const { result } = renderHook(() => useStudioHistory(capture, apply, tMock));

    expect(result.current.canUndo).toBe(false);
    expect(result.current.canRedo).toBe(false);

    // Edit studio level
    act(() => {
      result.current.pushUndo();
      state = { studio: { level: 'level_5', tan: 0 }, body: { chest: 0 } };
    });
    expect(result.current.canUndo).toBe(true);

    // Edit body chest
    act(() => {
      result.current.pushUndo();
      state = { studio: { level: 'level_5', tan: 0 }, body: { chest: 35 } };
    });

    // Save Snapshot A with both studio + body
    act(() => {
      result.current.handleSaveSlot('A', 'Lv 5 · Body');
    });
    expect(result.current.slotSummaries.A).toBe('Lv 5 · Body');

    // Undo once -> restores studio Lv 5, body chest 0 (still dirty, not clean baseline)
    let undoRes: { applied: boolean; isClean: boolean } = { applied: false, isClean: false };
    act(() => {
      undoRes = result.current.handleUndo();
    });
    expect(undoRes).toEqual({ applied: true, isClean: false });
    expect(state).toEqual({ studio: { level: 'level_5', tan: 0 }, body: { chest: 0 } });
    expect(result.current.canRedo).toBe(true);

    // Undo second time -> returns to initial clean baseline
    act(() => {
      undoRes = result.current.handleUndo();
    });
    expect(undoRes).toEqual({ applied: true, isClean: true });
    expect(state).toEqual({ studio: { level: 'level_3', tan: 0 }, body: { chest: 0 } });
    expect(result.current.canUndo).toBe(false);

    // Redo -> leaves clean baseline (isClean: false)
    let redoRes: { applied: boolean; isClean: boolean } = { applied: false, isClean: true };
    act(() => {
      redoRes = result.current.handleRedo();
    });
    expect(redoRes).toEqual({ applied: true, isClean: false });
    expect(state).toEqual({ studio: { level: 'level_5', tan: 0 }, body: { chest: 0 } });

    // Load Slot A -> restores BOTH studio and body atomically
    act(() => {
      result.current.handleLoadSlot('A');
    });
    expect(state).toEqual({ studio: { level: 'level_5', tan: 0 }, body: { chest: 35 } });
    expect(result.current.activeSlot).toBe('A');

    // Clear history (e.g. on saved variant switch)
    act(() => {
      result.current.clearHistory();
    });
    expect(result.current.canUndo).toBe(false);
    expect(result.current.canRedo).toBe(false);
    expect(result.current.activeSlot).toBeNull();
  });

  it('coalesces rapid slider drags within 350ms into one burst undo step and splits across keys or timeout', () => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date('2026-01-01T00:00:00Z'));

    let state: TestSnapshot = { studio: { level: 'level_3', tan: 0 }, body: { chest: 0 } };
    const capture = () => ({ studio: { ...state.studio }, body: { ...state.body } });
    const apply = (snap: TestSnapshot) => {
      state = { studio: { ...snap.studio }, body: { ...snap.body } };
    };

    const { result } = renderHook(() => useStudioHistory(capture, apply, tMock));

    // Rapid tan drag: 0 -> 10 -> 20 -> 30 within 350ms = ONE undo snapshot (tan: 0)
    act(() => {
      result.current.recordBurst('skinTan');
      state = { studio: { level: 'level_3', tan: 10 }, body: { chest: 0 } };
      vi.advanceTimersByTime(100);
      result.current.recordBurst('skinTan');
      state = { studio: { level: 'level_3', tan: 20 }, body: { chest: 0 } };
      vi.advanceTimersByTime(100);
      result.current.recordBurst('skinTan');
      state = { studio: { level: 'level_3', tan: 30 }, body: { chest: 0 } };
    });

    // Different key immediately starts a new step
    act(() => {
      result.current.recordBurst('bodyChest');
      state = { studio: { level: 'level_3', tan: 30 }, body: { chest: 20 } };
    });

    // Wait >350ms then drag bodyChest again -> starts another new step
    act(() => {
      vi.advanceTimersByTime(400);
      result.current.recordBurst('bodyChest');
      state = { studio: { level: 'level_3', tan: 30 }, body: { chest: 45 } };
    });

    // Undo 1 -> chest 20
    act(() => {
      result.current.handleUndo();
    });
    expect(state).toEqual({ studio: { level: 'level_3', tan: 30 }, body: { chest: 20 } });

    // Undo 2 -> chest 0, tan 30
    act(() => {
      result.current.handleUndo();
    });
    expect(state).toEqual({ studio: { level: 'level_3', tan: 30 }, body: { chest: 0 } });

    // Undo 3 -> tan 0 (all rapid tan ticks coalesced!)
    act(() => {
      result.current.handleUndo();
    });
    expect(state).toEqual({ studio: { level: 'level_3', tan: 0 }, body: { chest: 0 } });
    expect(result.current.canUndo).toBe(false);
  });
});
