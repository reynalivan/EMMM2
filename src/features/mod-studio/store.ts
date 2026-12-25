import { create } from 'zustand';

export interface ModStudioTarget {
  gameId: string;
  folderPath: string;
  folderName: string;
}

interface ModStudioModalState {
  target: ModStudioTarget | null;
  bulkTargets: ModStudioTarget[] | null;
  open: (target: ModStudioTarget) => void;
  openBulk: (targets: ModStudioTarget[]) => void;
  close: () => void;
  closeBulk: () => void;
}

export const useModStudioModalStore = create<ModStudioModalState>((set) => ({
  target: null,
  bulkTargets: null,
  open: (target) => set({ target }),
  openBulk: (bulkTargets) => set({ bulkTargets }),
  close: () => set({ target: null }),
  closeBulk: () => set({ bulkTargets: null }),
}));

export function openModStudioModal(target: ModStudioTarget): void {
  useModStudioModalStore.getState().open(target);
}

export function openBulkModStudioModal(targets: ModStudioTarget[]): void {
  if (targets.length === 0) return;
  useModStudioModalStore.getState().openBulk(targets);
}

export function closeModStudioModal(): void {
  useModStudioModalStore.getState().close();
}

export function closeBulkModStudioModal(): void {
  useModStudioModalStore.getState().closeBulk();
}
