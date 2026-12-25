import { create } from 'zustand';

export type DiscoverInstallAction = 'install' | 'install_exclusive' | 'download_only';

export type DiscoverInstallPhase =
  'queued' | 'installing' | 'installed' | 'awaiting_exclusive' | 'needs_review' | 'failed';

export interface TrackedDiscoverInstall {
  downloadId: string;
  gameId: string;
  modName: string;
  fileName: string;
  action: DiscoverInstallAction;
  targetObjectId: string | null;
  targetObjectName: string | null;
  targetObjectFolderPath: string | null;
  catalogEntryKey?: string | null;
  catalogName?: string | null;
  preConfirmedExclusive: boolean;
  phase: DiscoverInstallPhase;
  importedPath?: string | null;
  batchId?: string | null;
  error?: string | null;
  updatedAt: number;
}

export interface ExclusiveEnableCandidate {
  downloadId: string;
  gameId: string;
  modName: string;
  importedPath: string;
  objectName: string;
  enabledModNames: string[];
}

interface DiscoverInstallStore {
  tracked: Record<string, TrackedDiscoverInstall>;
  exclusivePrompt: ExclusiveEnableCandidate | null;
  trackDownload: (entry: Omit<TrackedDiscoverInstall, 'phase' | 'updatedAt'>) => void;
  updateTracked: (
    downloadId: string,
    patch: Partial<Pick<TrackedDiscoverInstall, 'phase' | 'importedPath' | 'batchId' | 'error'>>,
  ) => void;
  clearTracked: (downloadId: string) => void;
  setExclusivePrompt: (prompt: ExclusiveEnableCandidate | null) => void;
}

export const useDiscoverInstallStore = create<DiscoverInstallStore>((set) => ({
  tracked: {},
  exclusivePrompt: null,
  trackDownload: (entry) =>
    set((state) => ({
      tracked: {
        ...state.tracked,
        [entry.downloadId]: {
          ...entry,
          phase: entry.action === 'download_only' ? 'installed' : 'queued',
          updatedAt: Date.now(),
        },
      },
    })),
  updateTracked: (downloadId, patch) =>
    set((state) => {
      const current = state.tracked[downloadId];
      if (!current) return state;
      return {
        tracked: {
          ...state.tracked,
          [downloadId]: {
            ...current,
            ...patch,
            updatedAt: Date.now(),
          },
        },
      };
    }),
  clearTracked: (downloadId) =>
    set((state) => {
      if (!(downloadId in state.tracked)) return state;
      const next = { ...state.tracked };
      delete next[downloadId];
      return { tracked: next };
    }),
  setExclusivePrompt: (exclusivePrompt) => set({ exclusivePrompt }),
}));
