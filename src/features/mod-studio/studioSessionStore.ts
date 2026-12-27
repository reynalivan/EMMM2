import { create } from 'zustand';
import type { LightingPresetId, Mod3dPickedMesh } from '@/features/mod-3d-viewer/@x/mod-studio';

export interface StudioSessionState {
  inspectMode: boolean;
  compareOriginal: boolean;
  lightingPreset: LightingPresetId;
  activeViewport: '3d' | string;
  splitPct: number;
  confirmDiscardOpen: boolean;
  mergerOpen: boolean;
  variantDirty: boolean;
  pickedInspectHit: Mod3dPickedMesh | null;
  setInspectMode: (next: boolean | ((prev: boolean) => boolean)) => void;
  setCompareOriginal: (next: boolean | ((prev: boolean) => boolean)) => void;
  setLightingPreset: (preset: LightingPresetId) => void;
  setActiveViewport: (viewport: '3d' | string) => void;
  setSplitPct: (pct: number) => void;
  setConfirmDiscardOpen: (open: boolean) => void;
  setMergerOpen: (open: boolean) => void;
  setVariantDirty: (dirty: boolean) => void;
  setPickedInspectHit: (hit: Mod3dPickedMesh | null) => void;
  resetSession: () => void;
}

const INITIAL_SESSION = {
  inspectMode: false,
  compareOriginal: false,
  lightingPreset: 'studio' as LightingPresetId,
  activeViewport: '3d' as '3d' | string,
  splitPct: 50,
  confirmDiscardOpen: false,
  mergerOpen: false,
  variantDirty: false,
  pickedInspectHit: null as Mod3dPickedMesh | null,
};

/**
 * Deep session state for Mod Studio, lifting viewport, inspect, discard-guard,
 * and dirty-state invariants out of `ModStudioModal.tsx` into one testable store.
 */
export const useStudioSessionStore = create<StudioSessionState>((set) => ({
  ...INITIAL_SESSION,
  setInspectMode: (next) =>
    set((s) => ({ inspectMode: typeof next === 'function' ? next(s.inspectMode) : next })),
  setCompareOriginal: (next) =>
    set((s) => ({
      compareOriginal: typeof next === 'function' ? next(s.compareOriginal) : next,
    })),
  setLightingPreset: (lightingPreset) => set({ lightingPreset }),
  setActiveViewport: (activeViewport) => set({ activeViewport }),
  setSplitPct: (splitPct) => set({ splitPct }),
  setConfirmDiscardOpen: (confirmDiscardOpen) => set({ confirmDiscardOpen }),
  setMergerOpen: (mergerOpen) => set({ mergerOpen }),
  setVariantDirty: (variantDirty) => set({ variantDirty }),
  setPickedInspectHit: (pickedInspectHit) => set({ pickedInspectHit }),
  resetSession: () =>
    set({
      confirmDiscardOpen: false,
      compareOriginal: false,
      inspectMode: false,
      pickedInspectHit: null,
      activeViewport: '3d',
      variantDirty: false,
    }),
}));
