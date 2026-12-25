import { create } from 'zustand';

export type PersistentActionTone = 'info' | 'warning' | 'error';

export interface PersistentActionNotice {
  id: string;
  tone: PersistentActionTone;
  message: string;
  actionLabel: string;
  onAction: () => void | Promise<void>;
  dismissible?: boolean;
}

interface ActionBarState {
  notices: PersistentActionNotice[];
  upsertNotice: (notice: PersistentActionNotice) => void;
  removeNotice: (id: string) => void;
  clearNotices: () => void;
}

/**
 * Store for persistent dirty-state action notices that must NOT auto-dismiss
 * (e.g., pending reload/reconcile actions or elevated-admin drag-drop warning).
 */
export const useActionBarStore = create<ActionBarState>((set) => ({
  notices: [],
  upsertNotice: (notice) =>
    set((state) => {
      const idx = state.notices.findIndex((item) => item.id === notice.id);
      if (idx === -1) {
        return { notices: [...state.notices, notice] };
      }
      const next = [...state.notices];
      next[idx] = notice;
      return { notices: next };
    }),
  removeNotice: (id) =>
    set((state) => ({
      notices: state.notices.filter((item) => item.id !== id),
    })),
  clearNotices: () => set({ notices: [] }),
}));
