import { create } from 'zustand';

interface KeysheetState {
  open: boolean;
  setOpen: (open: boolean) => void;
  openKeysheet: () => void;
  closeKeysheet: () => void;
  toggleKeysheet: () => void;
}

export const useKeysheetStore = create<KeysheetState>((set) => ({
  open: false,
  setOpen: (open) => set({ open }),
  openKeysheet: () => set({ open: true }),
  closeKeysheet: () => set({ open: false }),
  toggleKeysheet: () => set((state) => ({ open: !state.open })),
}));
