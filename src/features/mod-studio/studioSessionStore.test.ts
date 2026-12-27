import { beforeEach, describe, expect, it } from 'vitest';
import { useStudioSessionStore } from './studioSessionStore';

describe('useStudioSessionStore', () => {
  beforeEach(() => {
    useStudioSessionStore.getState().resetSession();
    useStudioSessionStore.getState().setLightingPreset('studio');
    useStudioSessionStore.getState().setSplitPct(50);
    useStudioSessionStore.getState().setMergerOpen(false);
  });

  it('tracks dirty, inspect, compare, and resets session invariants atomically', () => {
    const store = useStudioSessionStore.getState();
    store.setVariantDirty(true);
    store.setInspectMode((prev) => !prev);
    store.setCompareOriginal(true);
    store.setActiveViewport('diffuse.dds');
    store.setConfirmDiscardOpen(true);

    expect(useStudioSessionStore.getState().variantDirty).toBe(true);
    expect(useStudioSessionStore.getState().inspectMode).toBe(true);
    expect(useStudioSessionStore.getState().activeViewport).toBe('diffuse.dds');

    useStudioSessionStore.getState().resetSession();
    const after = useStudioSessionStore.getState();
    expect(after.variantDirty).toBe(false);
    expect(after.inspectMode).toBe(false);
    expect(after.compareOriginal).toBe(false);
    expect(after.activeViewport).toBe('3d');
    expect(after.confirmDiscardOpen).toBe(false);
    expect(after.pickedInspectHit).toBeNull();
  });
});
