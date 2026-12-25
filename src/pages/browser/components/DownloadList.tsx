import { useTranslation } from 'react-i18next';
import VirtualList from '@/shared/ui/components/ui/VirtualList';
import { DOWNLOADS_VIRTUAL_THRESHOLD } from '../downloadPresentation';
import type { BrowserDownloadItem } from '../types';
import { DownloadRow } from './DownloadManagerPanel';

const getDownloadItemKey = (item: BrowserDownloadItem) => item.id;

export interface DownloadListProps {
  items: ReadonlyArray<BrowserDownloadItem>;
  queuePositionById: Map<string, number>;
  variant?: 'compact' | 'full';
  virtualizedClassName?: string;
  plainClassName?: string;
  onRemoveFromList: (id: string) => void;
  onDeleteFile: (id: string) => void;
  onRename: (id: string, filename: string) => Promise<unknown>;
  onOpenFile: (id: string) => void;
  onOpenLocation: (id: string) => void;
  onCancel: (id: string) => void;
  onPause: (id: string) => void;
  onResume: (id: string) => void;
  onMoveToTop?: (id: string) => void;
  onRefreshLink: (id: string) => void;
  onOpenSource: (id: string) => void;
  onRetry: (id: string) => void;
  onOpenModInbox?: () => void;
}

export function DownloadList({
  items,
  queuePositionById,
  variant = 'compact',
  virtualizedClassName,
  plainClassName,
  onRemoveFromList,
  onDeleteFile,
  onRename,
  onOpenFile,
  onOpenLocation,
  onCancel,
  onPause,
  onResume,
  onMoveToTop,
  onRefreshLink,
  onOpenSource,
  onRetry,
  onOpenModInbox,
}: DownloadListProps) {
  const { t } = useTranslation('browser');
  const usesVirtualList = items.length > DOWNLOADS_VIRTUAL_THRESHOLD;

  const renderRow = (item: BrowserDownloadItem) => (
    <DownloadRow
      key={item.id}
      item={item}
      variant={variant}
      queuePosition={queuePositionById.get(item.id) ?? null}
      onRemoveFromList={() => onRemoveFromList(item.id)}
      onDeleteFile={() => onDeleteFile(item.id)}
      onRename={(filename) => onRename(item.id, filename)}
      onOpenFile={() => onOpenFile(item.id)}
      onOpenLocation={() => onOpenLocation(item.id)}
      onCancel={() => onCancel(item.id)}
      onPause={() => onPause(item.id)}
      onResume={() => onResume(item.id)}
      onMoveToTop={onMoveToTop ? () => onMoveToTop(item.id) : undefined}
      onRefreshLink={() => onRefreshLink(item.id)}
      onOpenSource={() => onOpenSource(item.id)}
      onRetry={() => onRetry(item.id)}
      onOpenModInbox={onOpenModInbox}
    />
  );

  if (usesVirtualList) {
    const virtual = (
      <VirtualList
        items={[...items]}
        getItemKey={getDownloadItemKey}
        estimateSize={() => 92}
        ariaLabel={t('downloads.title')}
        className="scrollbar-thin scrollbar-track-transparent scrollbar-thumb-base-content/20"
        renderItem={renderRow}
      />
    );
    return virtualizedClassName ? <div className={virtualizedClassName}>{virtual}</div> : virtual;
  }

  return <div className={plainClassName}>{items.map(renderRow)}</div>;
}
