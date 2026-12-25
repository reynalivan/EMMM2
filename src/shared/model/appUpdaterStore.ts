import { formatAppError } from '@/shared/lib/appError';
import { create } from 'zustand';
import { Channel } from '@tauri-apps/api/core';
import { commands } from '@/shared/api/tauri/bindings';
import type { AppUpdateInfo, AppUpdateProgress } from '@/shared/api/tauri/bindings.gen';

export interface UpdateProgress {
  downloaded: number;
  total: number | null;
}

interface UpdaterOperation {
  readonly kind: 'idle' | 'checking' | 'installing';
}

interface AppUpdaterState {
  operation: UpdaterOperation;
  update: AppUpdateInfo | null;
  progress: UpdateProgress | null;
  error: string | null;
  hasChecked: boolean;
  checkForUpdate: (options?: { silent?: boolean }) => Promise<void>;
  downloadAndInstall: () => Promise<void>;
  dismiss: () => void;
}

const IDLE_OPERATION: UpdaterOperation = { kind: 'idle' };

export const useAppUpdaterStore = create<AppUpdaterState>((set, get) => ({
  operation: IDLE_OPERATION,
  update: null,
  progress: null,
  error: null,
  hasChecked: false,

  checkForUpdate: async (options) => {
    if (get().operation.kind !== 'idle') return;
    const operation: UpdaterOperation = { kind: 'checking' };
    set({ operation, ...(options?.silent ? {} : { error: null, progress: null }) });
    try {
      const update = await commands.checkAppUpdate();
      if (get().operation !== operation) return;
      set({ update, hasChecked: true, operation: IDLE_OPERATION });
    } catch (e) {
      if (get().operation !== operation) return;
      set({
        ...(options?.silent ? {} : { error: formatAppError(e) }),
        operation: IDLE_OPERATION,
      });
    }
  },

  downloadAndInstall: async () => {
    const targetUpdate = get().update;
    if (!targetUpdate || get().operation.kind !== 'idle') return;
    if (targetUpdate.canSelfUpdate === false) {
      set({
        error:
          targetUpdate.manualUpdateReason ??
          `Install folder is not writable: ${targetUpdate.installDir}`,
      });
      return;
    }
    const operation: UpdaterOperation = { kind: 'installing' };
    set({ operation, error: null, progress: { downloaded: 0, total: null } });
    try {
      const progressChannel = new Channel<AppUpdateProgress>();
      let downloadFinished = false;
      progressChannel.onmessage = (event) => {
        if (get().operation !== operation || downloadFinished) return;
        if (event.event === 'Started') {
          set({ progress: { downloaded: 0, total: event.data.contentLength ?? null } });
        } else if (event.event === 'Progress') {
          const previous = get().progress;
          set({
            progress: {
              downloaded: (previous?.downloaded ?? 0) + event.data.chunkLength,
              total: previous?.total ?? null,
            },
          });
        } else if (event.event === 'Finished') {
          downloadFinished = true;
          const previous = get().progress;
          set({
            progress: {
              downloaded: previous?.total ?? previous?.downloaded ?? 0,
              total: previous?.total ?? null,
            },
          });
        }
      };
      await commands.installAppUpdate(targetUpdate.version, progressChannel);
      // A successful install exits/restarts the app; retain admission until then.
    } catch (e) {
      if (get().operation !== operation) return;
      set({ error: formatAppError(e), operation: IDLE_OPERATION, progress: null });
    }
  },

  dismiss: () => {
    if (get().operation.kind !== 'idle') return;
    set({ update: null, progress: null, error: null, hasChecked: false });
  },
}));
