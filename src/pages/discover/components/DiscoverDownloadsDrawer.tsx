import type { RefObject } from 'react';
import { useTranslation } from 'react-i18next';
import type { BrowserDownloadDto } from '@/shared/api/tauri/bindings';
import { DownloadsSidebar } from '@/shared/ui/components/downloads/DownloadsSidebar';
import type { TrackedDiscoverInstall } from '../model/useDiscoverInstallStore';

interface DiscoverDownloadsDrawerProps {
  open: boolean;
  downloads: BrowserDownloadDto[];
  trackedInstalls: Record<string, TrackedDiscoverInstall>;
  queuePositionById: ReadonlyMap<string, number>;
  pausePending: boolean;
  resumePending: boolean;
  cancelPending: boolean;
  retryPending?: boolean;
  clearPending?: boolean;
  returnFocusRef?: RefObject<HTMLButtonElement | null>;
  onPause: (id: string) => void;
  onResume: (id: string) => void;
  onCancel: (id: string) => void;
  onRetry?: (id: string) => void;
  onClearFinished?: (ids: string[]) => void;
  onSelectModId?: (modId: number) => void;
  onOpenFullDownloads: () => void;
  onOpenModInbox: () => void;
  onClose: () => void;
}

export function DiscoverDownloadsDrawer({
  open,
  downloads,
  trackedInstalls,
  queuePositionById,
  pausePending,
  resumePending,
  cancelPending,
  retryPending = false,
  clearPending = false,
  returnFocusRef,
  onPause,
  onResume,
  onCancel,
  onRetry,
  onClearFinished,
  onSelectModId,
  onOpenFullDownloads,
  onOpenModInbox,
  onClose,
}: DiscoverDownloadsDrawerProps) {
  const { t } = useTranslation('discover');

  return (
    <DownloadsSidebar
      open={open}
      layout="drawer"
      downloads={downloads}
      trackedInstalls={trackedInstalls}
      queuePositionById={queuePositionById}
      title={t('queue.title', 'Downloads')}
      emptyLabel={t('queue.empty', 'No downloads yet')}
      openFullLabel={t('queue.open_full_page', 'Open Downloads')}
      clearLabel={t('queue.clear_finished', 'Clear')}
      pausePending={pausePending}
      resumePending={resumePending}
      cancelPending={cancelPending}
      retryPending={retryPending}
      clearPending={clearPending}
      returnFocusRef={returnFocusRef}
      onPause={onPause}
      onResume={onResume}
      onCancel={onCancel}
      onRetry={onRetry}
      onClearFinished={onClearFinished}
      onSelectModId={onSelectModId}
      onOpenFullDownloads={onOpenFullDownloads}
      onOpenModInbox={onOpenModInbox}
      onClose={onClose}
    />
  );
}
