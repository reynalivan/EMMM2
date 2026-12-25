import { useAppUpdaterStore, type UpdateProgress } from '@/shared/model/appUpdaterStore';

export type { UpdateProgress };

export function useAppUpdater() {
  const {
    operation,
    update,
    progress,
    error,
    hasChecked,
    checkForUpdate,
    downloadAndInstall,
    dismiss,
  } = useAppUpdaterStore();
  return {
    update,
    isChecking: operation.kind === 'checking',
    isInstalling: operation.kind === 'installing',
    progress,
    error,
    hasChecked,
    checkForUpdate: () => checkForUpdate(),
    downloadAndInstall,
    dismiss,
  };
}
