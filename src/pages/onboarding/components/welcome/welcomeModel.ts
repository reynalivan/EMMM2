import type {
  DiskReconcilePhase,
  DiskReconcileStatus,
  OnboardingIndexingSnapshotProgress,
} from '@/shared/api/tauri/bindings';

export type Screen = 'welcome' | 'auto-detect' | 'manual' | 'result';

export const EASE_OUT: [number, number, number, number] = [0.22, 1, 0.36, 1];
export const RECONCILE_PHASE_COUNT = 4;
export const SNAPSHOT_PHASE_ORDER: Record<OnboardingIndexingSnapshotProgress['phase'], number> = {
  Metadata: 0,
  Classifying: 1,
  Ready: 2,
  Rechecking: 3,
};

export function isAppliedReconcileStatus(status: DiskReconcileStatus): boolean {
  return status === 'Applied' || status === 'AppliedWithFolderConflicts';
}

export function activityTranslationKey(
  phase: DiskReconcilePhase | undefined,
  folderName: string | null | undefined,
): string {
  switch (phase) {
    case 'ScanningRoots':
      return folderName ? 'scanning' : 'scanning_without_folder';
    case 'Projecting':
      return 'projecting';
    case 'Finalizing':
      return 'finalizing';
    case 'Completed':
      return 'completed';
    case 'Failed':
      return 'failed';
    case 'DiscoveringRoots':
    default:
      return 'discovering';
  }
}

export function displayRootName(root: string | null | undefined): string | null {
  if (!root || root === '.') return null;
  const normalized = root.replace(/\\/g, '/');
  return normalized.slice(normalized.lastIndexOf('/') + 1) || null;
}

export function reconcileStep(phase: DiskReconcilePhase | undefined): number {
  switch (phase) {
    case 'ScanningRoots':
      return 2;
    case 'Projecting':
      return 3;
    case 'Finalizing':
    case 'Completed':
    case 'Failed':
      return 4;
    case 'DiscoveringRoots':
    default:
      return 1;
  }
}
