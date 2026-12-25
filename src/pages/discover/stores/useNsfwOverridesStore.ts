import { create } from 'zustand';

export type NsfwOverrideValue = 'show' | 'blur';

const STORAGE_KEY = 'emmm:discover:nsfw-overrides';

function readInitialOverrides(): Record<number, NsfwOverrideValue> {
  if (typeof window === 'undefined') return {};
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY);
    if (!raw) return {};
    const parsed = JSON.parse(raw) as Record<string, unknown>;
    const clean: Record<number, NsfwOverrideValue> = {};
    for (const [key, value] of Object.entries(parsed)) {
      const id = Number(key);
      if (Number.isInteger(id) && id > 0 && (value === 'show' || value === 'blur')) {
        clean[id] = value;
      }
    }
    return clean;
  } catch {
    return {};
  }
}

function persistOverrides(overrides: Record<number, NsfwOverrideValue>) {
  if (typeof window === 'undefined') return;
  try {
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify(overrides));
  } catch {
    // Ignore storage quota errors in restricted WebView environments.
  }
}

interface NsfwOverridesState {
  overrides: Record<number, NsfwOverrideValue>;
  setOverride: (modId: number, value: NsfwOverrideValue) => void;
  clearOverride: (modId: number) => void;
  clearAll: () => void;
}

export const useNsfwOverridesStore = create<NsfwOverridesState>((set) => ({
  overrides: readInitialOverrides(),
  setOverride: (modId, value) =>
    set((state) => {
      const next = { ...state.overrides, [modId]: value };
      persistOverrides(next);
      return { overrides: next };
    }),
  clearOverride: (modId) =>
    set((state) => {
      if (!(modId in state.overrides)) return state;
      const next = { ...state.overrides };
      delete next[modId];
      persistOverrides(next);
      return { overrides: next };
    }),
  clearAll: () => {
    persistOverrides({});
    set({ overrides: {} });
  },
}));
