import { create } from 'zustand';

interface ConflictModalState {
  open: boolean;
  focusModPath: string | null;
  openModal: (focusModPath?: string | null) => void;
  closeModal: () => void;
}

export const useConflictModalStore = create<ConflictModalState>((set) => ({
  open: false,
  focusModPath: null,
  openModal: (focusModPath = null) => set({ open: true, focusModPath }),
  closeModal: () => set({ open: false, focusModPath: null }),
}));

export function openConflictModal(focusModPath: string | null = null): void {
  useConflictModalStore.getState().openModal(focusModPath);
}

export function closeConflictModal(): void {
  useConflictModalStore.getState().closeModal();
}
