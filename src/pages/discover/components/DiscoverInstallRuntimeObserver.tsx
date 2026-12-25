import { useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import { useAppStore } from '@/app/store';
import { formatAppError } from '@/shared/lib/appError';
import { toast } from '@/shared/ui/toast';
import { useDiscoverDownloads, useDiscoverObjects } from '../hooks/useDiscoverData';
import {
  enableImportedModExclusively,
  useDiscoverInstallQueue,
} from '../hooks/useDiscoverInstallQueue';
import { useDiscoverInstallStore } from '../model/useDiscoverInstallStore';
import { DiscoverExclusiveConfirmModal } from './DiscoverExclusiveConfirmModal';

/**
 * Keeps Discover's auto-install pipeline and exclusive-enable confirmation dialog
 * alive even when the user leaves the Discover page while an archive downloads.
 */
export function DiscoverInstallRuntimeObserver() {
  const { t } = useTranslation('discover');
  const queryClient = useQueryClient();
  const activeGameId = useAppStore((state) => state.activeGameId);
  const setWorkspaceView = useAppStore((state) => state.setWorkspaceView);
  const hasTrackedPending = useDiscoverInstallStore((state) =>
    Object.values(state.tracked).some(
      (entry) =>
        entry.action !== 'download_only' &&
        (entry.phase === 'queued' || entry.phase === 'installing'),
    ),
  );
  const updateTrackedInstall = useDiscoverInstallStore((state) => state.updateTracked);
  const exclusivePrompt = useDiscoverInstallStore((state) => state.exclusivePrompt);
  const setExclusivePrompt = useDiscoverInstallStore((state) => state.setExclusivePrompt);
  const [confirmingExclusive, setConfirmingExclusive] = useState(false);

  const { data: downloads = [] } = useDiscoverDownloads(hasTrackedPending ? activeGameId : null);
  const { data: objects = [] } = useDiscoverObjects(hasTrackedPending ? activeGameId : null);

  useDiscoverInstallQueue({
    gameId: hasTrackedPending ? activeGameId : null,
    downloads,
    objects,
    onOpenModInbox: () => setWorkspaceView('mod-inbox'),
  });

  if (!exclusivePrompt || exclusivePrompt.gameId !== activeGameId) return null;

  return (
    <DiscoverExclusiveConfirmModal
      open
      modName={exclusivePrompt.modName}
      objectName={exclusivePrompt.objectName}
      enabledModNames={exclusivePrompt.enabledModNames}
      confirmLabel={t('exclusive.confirm_enable_only', 'Enable Only This')}
      cancelLabel={t('exclusive.keep_for_later', 'Keep for Later')}
      busy={confirmingExclusive}
      onConfirm={() => {
        const prompt = exclusivePrompt;
        setConfirmingExclusive(true);
        void enableImportedModExclusively(
          prompt.gameId,
          prompt.importedPath,
          prompt.modName,
          queryClient,
        )
          .then(() => {
            updateTrackedInstall(prompt.downloadId, { phase: 'installed' });
            setExclusivePrompt(null);
          })
          .catch((err) => {
            toast.error(formatAppError(err));
          })
          .finally(() => {
            setConfirmingExclusive(false);
          });
      }}
      onCancel={() => {
        updateTrackedInstall(exclusivePrompt.downloadId, { phase: 'installed' });
        setExclusivePrompt(null);
      }}
    />
  );
}
