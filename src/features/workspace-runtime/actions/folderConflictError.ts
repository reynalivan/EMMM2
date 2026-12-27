import i18n from 'i18next';
import { useAppStore } from '@/app/store';
import { runCoordinatedDiskReconcile } from '@/shared/lib/diskReconcileCoordinator';
import { formatAppError } from '@/shared/lib/appError';
import { toast } from '@/shared/ui/toast';
import { openFolderConflictManagerDialog } from '../state/workspaceDialogs';

const FOLDER_CONFLICT_ERROR_MARKERS = [
  'Resolve folder name conflicts affecting this mod before modifying it',
  'Resolve folder name conflicts affecting this mod before opening it',
] as const;

export function isFolderConflictMutationError(error: unknown): boolean {
  const message = formatAppError(error);
  return FOLDER_CONFLICT_ERROR_MARKERS.some((marker) => message.includes(marker));
}

export async function openFolderConflictsForGame(gameId: string | null | undefined): Promise<void> {
  if (!gameId) {
    openFolderConflictManagerDialog();
    return;
  }

  const appStore = useAppStore.getState();
  const cached = appStore.folderConflictsByGame[gameId] ?? [];
  if (cached.length === 0) {
    const report = await runCoordinatedDiskReconcile({
      gameId,
      reason: 'ManualRepair',
      scopePaths: null,
      forceFull: true,
    }).catch(() => null);
    if (report) {
      appStore.applyFolderConflictReconcileResult(report);
    }
  }

  if (useAppStore.getState().activeGameId === gameId) {
    openFolderConflictManagerDialog();
  }
}

export function getFolderConflictResolveLabel(): string {
  return i18n.t('folder_grid:conflict_manager.resolve', { defaultValue: 'Resolve' });
}

export function notifyFolderConflictMutationError(
  error: unknown,
  gameId: string | null | undefined,
  options?: { onOpen?: () => void },
): boolean {
  if (!isFolderConflictMutationError(error)) {
    return false;
  }

  toast.withAction(
    'error',
    formatAppError(error),
    {
      label: getFolderConflictResolveLabel(),
      onClick: () => {
        options?.onOpen?.();
        void openFolderConflictsForGame(gameId);
      },
    },
    8000,
  );
  return true;
}
