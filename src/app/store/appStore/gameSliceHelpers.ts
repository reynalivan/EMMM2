import { listen } from '@tauri-apps/api/event';
import type {
  DiskReconcileProgress,
  DiskReconcileReason,
  DiskReconcileResult,
  FolderNameConflictGroup,
  GameActivationStatus,
  RenameConfirmationGroup,
  RuntimeSyncStatus,
} from '@/shared/api/tauri/bindings';

/** Disk Reconcile bookkeeping for one game. */
export interface DiskReconcileEntry {
  /** Epoch ms of the last successful reconcile. */
  at: number;
  /** Disk changed since that reconcile, so the next read must re-sync. */
  pending: boolean;
  /** Non-null while the mods folder is gone; the message explains why. */
  unavailable: string | null;
  /** Latest measured scan progress, cleared by every terminal result. */
  progress: DiskReconcileProgress | null;
  /** Monotonic backend revision of the newest disk observation for this game. */
  revision: number;
}

export const EMPTY_DISK_RECONCILE: DiskReconcileEntry = {
  at: 0,
  pending: false,
  unavailable: null,
  progress: null,
  revision: 0,
};

export interface StartupActivationRequest {
  gameId: string;
  requestSequence: number;
  generation: number | null;
}

export interface SetActiveGameOptions {
  /**
   * The caller already has a screen that will fetch the workspace data. Do
   * not keep a route transition open just to warm the same query cache.
   */
  deferWorkspacePrefetch?: boolean;
  /** Onboarding must observe activation completion before leaving its gate. */
  requireActivationStatusListener?: boolean;
}

export const runtimePhaseOrder: Record<RuntimeSyncStatus['phase'], number> = {
  queued: 0,
  running: 1,
  succeeded: 2,
  needs_manual_reload: 2,
  failed: 2,
};

export const activationPhaseOrder: Record<GameActivationStatus['phase'], number> = {
  syncing: 0,
  ready: 1,
  source_unavailable: 1,
  failed: 1,
};

export function activationStatusInformationScore(status: GameActivationStatus): number {
  return (
    Number(status.reconcile_revision !== null) +
    Number(status.runtime_sync_generation !== null) +
    Number(status.error !== null)
  );
}

export type FolderConflictReportStatus = 'open' | 'resolvedExternally' | 'cleared';

/** Latest disk-authoritative folder-conflict report for one game. */
export interface FolderConflictReport {
  revision: number;
  groups: FolderNameConflictGroup[];
  status: FolderConflictReportStatus;
  reason: DiskReconcileReason;
}

export interface GameSlice {
  // Global Settings (Persisted in config.json)
  activeGameId: string | null;
  /** The latest selection while its backend activation request is pending. */
  requestedGameId: string | null;
  /** Origin of the startup selection; never grants disk mutation readiness. */
  startupRecoveryGameId: string | null;
  autoCloseLauncher: boolean;

  // One entry per game so the three fields can never drift apart.
  diskReconcileByGame: Record<string, DiskReconcileEntry>;
  folderConflictsByGame: Record<string, FolderNameConflictGroup[]>;
  folderConflictReportsByGame: Record<string, FolderConflictReport>;
  renameConfirmationsByGame: Record<string, RenameConfirmationGroup[]>;
  runtimeSyncByGame: Record<string, RuntimeSyncStatus>;
  gameActivationByGame: Record<string, GameActivationStatus>;

  initStore: () => Promise<void>;
  takeStartupDiskReconcileResults: (gameId: string) => DiskReconcileResult[];
  setActiveGameId: (id: string | null, options?: SetActiveGameOptions) => Promise<void>;
  setAutoCloseLauncher: (enabled: boolean) => Promise<void>;
  setDiskReconcileTimestamp: (gameId: string, timestamp: number) => void;
  setDiskReconcileProgress: (gameId: string, progress: DiskReconcileProgress | null) => void;
  markDiskReconcilePending: (gameId: string, dirty: boolean) => void;
  setDiskSourceUnavailable: (gameId: string, message: string | null) => void;
  setFolderConflicts: (gameId: string, conflicts: FolderNameConflictGroup[]) => void;
  applyFolderConflictReconcileResult: (result: DiskReconcileResult) => boolean;
  setRenameConfirmations: (gameId: string, groups: RenameConfirmationGroup[]) => void;
  setRuntimeSyncStatus: (status: RuntimeSyncStatus) => void;
  setGameActivationStatus: (status: GameActivationStatus) => void;
}

let runtimeSyncListenerReady: Promise<void> | null = null;
let gameActivationListenerReady: Promise<void> | null = null;

function ensureRuntimeSyncListener(
  get: () => Pick<GameSlice, 'setRuntimeSyncStatus' | 'setGameActivationStatus'>,
): Promise<void> {
  if (!runtimeSyncListenerReady) {
    runtimeSyncListenerReady = listen<RuntimeSyncStatus>('runtime_sync:status', (event) => {
      get().setRuntimeSyncStatus(event.payload);
    })
      .then(() => undefined)
      .catch((error) => {
        runtimeSyncListenerReady = null;
        throw error;
      });
  }
  return runtimeSyncListenerReady;
}

function ensureGameActivationListener(
  get: () => Pick<GameSlice, 'setRuntimeSyncStatus' | 'setGameActivationStatus'>,
): Promise<void> {
  if (!gameActivationListenerReady) {
    gameActivationListenerReady = listen<GameActivationStatus>(
      'game_activation:status',
      (event) => {
        get().setGameActivationStatus(event.payload);
      },
    )
      .then(() => undefined)
      .catch((error) => {
        gameActivationListenerReady = null;
        throw error;
      });
  }
  return gameActivationListenerReady;
}

export function ensureRuntimeStatusListeners(
  get: () => Pick<GameSlice, 'setRuntimeSyncStatus' | 'setGameActivationStatus'>,
) {
  return Promise.allSettled([ensureRuntimeSyncListener(get), ensureGameActivationListener(get)]);
}
