import { listen } from '@tauri-apps/api/event';
import { commands } from '../../../shared/api/tauri/bindings';
import { formatAppError } from '../../../shared/lib/appError';
import { runCoordinatedDiskReconcile } from '@/shared/lib/diskReconcileCoordinator';
import { toast } from '@/shared/ui/toast';
import { useAppStore } from '@/app/store';
import type {
  WorkspaceNode,
  WorkspaceObjectNode,
  WorkspaceSwitchInput,
} from '@/entities/workspace';
import {
  openFolderConflictManagerDialog,
  openRenameConfirmationDialog,
} from '../state/workspaceDialogs';
import { WorkspaceProjectionTracker } from './workspaceProjectionTracker';

export type WorkspaceSwitchSurface = 'folder_grid' | 'preview' | 'object_list' | 'collections';

export type WorkspaceSwitchFallbackClass = 'folderSwitch' | 'objectSwitch';
export interface WorkspaceSwitchEffectsOptions {
  publish?: boolean;
  replayPathRewrites?: boolean;
  gameId?: string;
  onSyncError?: (error: unknown) => void;
  shouldNotifySyncError?: () => boolean;
}

export interface WorkspaceRenameConflictPayload {
  type: 'RenameConflict';
  attempted_target: string;
  existing_path: string;
  base_name: string;
}

let latestIntentRevision = 0;

export function nextWorkspaceIntentRevision(): number {
  latestIntentRevision = Math.max(Date.now() * 1_000, latestIntentRevision + 1);
  return latestIntentRevision;
}

export function admitWorkspaceIntentOverride(
  gameId: string,
  targets: WorkspaceSwitchInput['target'][],
  revision: number,
): void {
  void commands.admitWorkspaceSwitchIntent(gameId, targets, revision).catch((error: unknown) => {
    console.error('[WorkspaceSwitch] Could not admit latest intent:', error);
  });
}
export const projectionTracker = new WorkspaceProjectionTracker(
  (gameId) => commands.getWorkspaceSwitchSnapshot(gameId),
  (gameId) => isWorkspaceGameCurrent(gameId),
);
export const subscribeWorkspaceRootEpoch = projectionTracker.onEpochChange.bind(projectionTracker);
export const primeWorkspaceRootEpoch = projectionTracker.prime.bind(projectionTracker);
export const invalidateWorkspaceRootEpoch = projectionTracker.invalidate.bind(projectionTracker);
let projectionListenerReady: Promise<boolean> | null = null;

interface WorkspaceSwitchProjectedEvent {
  game_id: string;
  disk_revision: number;
  source_epoch?: string;
}

export function recordWorkspaceProjectedRevision(
  gameId: string,
  revision: number,
  sourceEpoch?: string,
): void {
  projectionTracker.record(gameId, revision, sourceEpoch);
}

export function ensureWorkspaceProjectionListener(): Promise<boolean> {
  projectionListenerReady ??= listen<WorkspaceSwitchProjectedEvent>(
    'workspace_switch:projected',
    ({ payload }) => {
      recordWorkspaceProjectedRevision(
        payload.game_id,
        payload.disk_revision,
        payload.source_epoch,
      );
    },
  ).then(
    () => true,
    (error: unknown) => {
      projectionListenerReady = null;
      console.error('[WorkspaceSwitch] Projection listener unavailable:', error);
      return false;
    },
  );
  return projectionListenerReady;
}

export function waitForWorkspaceProjection(
  gameId: string,
  revision: number,
  sourceEpoch?: string,
): Promise<void> {
  void ensureWorkspaceProjectionListener();
  return projectionTracker.wait(gameId, revision, sourceEpoch);
}

export function isWorkspaceObjectNode(node: WorkspaceNode): node is WorkspaceObjectNode {
  return node.node_kind === 'object';
}

export function parseRenameConflict(error: unknown): WorkspaceRenameConflictPayload | null {
  const raw =
    typeof error === 'object' &&
    error !== null &&
    'type' in error &&
    error.type === 'Io' &&
    'payload' in error &&
    typeof error.payload === 'string'
      ? error.payload
      : error instanceof Error
        ? error.message
        : String(error);
  if (!raw.includes('"type":"RenameConflict"')) {
    return null;
  }

  try {
    const parsed: unknown = JSON.parse(raw);
    if (
      typeof parsed !== 'object' ||
      parsed === null ||
      !('type' in parsed) ||
      parsed.type !== 'RenameConflict' ||
      !('attempted_target' in parsed) ||
      typeof parsed.attempted_target !== 'string' ||
      !('existing_path' in parsed) ||
      typeof parsed.existing_path !== 'string' ||
      !('base_name' in parsed) ||
      typeof parsed.base_name !== 'string'
    ) {
      return null;
    }
    return parsed as WorkspaceRenameConflictPayload;
  } catch {
    return null;
  }
}

export async function showWorkspaceRenameConflictDialog(
  gameId: string,
  error: unknown,
): Promise<boolean> {
  if (!parseRenameConflict(error)) return false;
  const report = await runCoordinatedDiskReconcile({
    gameId,
    reason: 'ManualRepair',
    scopePaths: null,
    forceFull: true,
  }).catch(() => null);
  if (!isWorkspaceGameCurrent(gameId)) return true;

  const appStore = useAppStore.getState();
  const appliedReport = report ? appStore.applyFolderConflictReconcileResult(report) : false;
  if (report?.status === 'AppliedWithFolderConflicts' && report.folder_conflicts.length > 0) {
    if (appliedReport) {
      appStore.setRenameConfirmations(gameId, []);
      openFolderConflictManagerDialog();
    }
  } else if (
    report?.status === 'NeedsRenameConfirmation' &&
    report.rename_confirmations.length > 0
  ) {
    if (appliedReport) {
      appStore.setRenameConfirmations(gameId, report.rename_confirmations);
      openRenameConfirmationDialog();
    }
  } else {
    toast.error(formatAppError(error));
  }
  return true;
}

export function isWorkspaceGameCurrent(gameId: string): boolean {
  return useAppStore.getState().activeGameId === gameId;
}
