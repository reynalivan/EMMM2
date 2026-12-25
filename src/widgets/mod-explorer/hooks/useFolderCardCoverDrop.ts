import { useState, type DragEvent } from 'react';
import { extractSafeHttpsImageUrl } from '@/shared/lib/imageUrlClipboard';

interface UseFolderCardCoverDropOptions {
  folderPath: string;
  folderName: string;
  mutationsDisabled: boolean;
  isConflictGroup: boolean;
  isImageDropTarget: boolean;
  onDropImageUrl?: (folderPath: string, objectName: string, imageUrl: string) => void;
}

export function useFolderCardCoverDrop({
  folderPath,
  folderName,
  mutationsDisabled,
  isConflictGroup,
  isImageDropTarget,
  onDropImageUrl,
}: UseFolderCardCoverDropOptions) {
  const [isUrlDragOver, setIsUrlDragOver] = useState(false);
  const canAcceptCoverDrop = !mutationsDisabled && !isConflictGroup;
  const showCoverDropHighlight = canAcceptCoverDrop && (isImageDropTarget || isUrlDragOver);

  const handleCardDragOver = (event: DragEvent<HTMLDivElement>) => {
    if (!canAcceptCoverDrop || !onDropImageUrl) return;
    if (
      event.dataTransfer?.types?.includes('text/uri-list') ||
      event.dataTransfer?.types?.includes('text/plain')
    ) {
      event.preventDefault();
      event.dataTransfer.dropEffect = 'copy';
      if (!isUrlDragOver) setIsUrlDragOver(true);
    }
  };

  const handleCardDragLeave = (event: DragEvent<HTMLDivElement>) => {
    if (!event.currentTarget.contains(event.relatedTarget as Node | null) && isUrlDragOver) {
      setIsUrlDragOver(false);
    }
  };

  const handleCardDrop = (event: DragEvent<HTMLDivElement>) => {
    if (isUrlDragOver) setIsUrlDragOver(false);
    if (!canAcceptCoverDrop || !onDropImageUrl) return;
    if (event.dataTransfer?.files && event.dataTransfer.files.length > 0) return;
    const droppedUri =
      event.dataTransfer?.getData('text/uri-list')?.trim() ||
      event.dataTransfer?.getData('text/plain')?.trim() ||
      '';
    const safeUrl = droppedUri ? extractSafeHttpsImageUrl(droppedUri) : null;
    if (safeUrl) {
      event.preventDefault();
      event.stopPropagation();
      onDropImageUrl(folderPath, folderName, safeUrl);
    }
  };

  return {
    canAcceptCoverDrop,
    showCoverDropHighlight,
    handleCardDragOver,
    handleCardDragLeave,
    handleCardDrop,
  };
}
