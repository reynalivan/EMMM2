import { useMemo } from 'react';
import type { QueryClient } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import { BatchCropQueueModal } from '@/features/thumbnail-crop';
import type { ModInfoUpdate, ThumbnailCrop } from '@/shared/api/tauri/bindings.gen';
import { formatAppError } from '@/shared/lib/appError';
import { publishQueryScopes } from '@/shared/lib/queryRefresh';
import { getFileUrl, withImageRefreshKey } from '@/shared/lib/utils';
import { toast } from '@/shared/ui/toast';
import ThumbnailCropModal from './ThumbnailCropModal';

interface PreviewCropModalsProps {
  queryClient: QueryClient;
  interactiveActivePath: string | null;
  images: string[];
  dataUpdatedAt: number;
  modName: string;
  initialCrop: ThumbnailCrop | null;
  isBatchCropOpen: boolean;
  isCropModalOpen: boolean;
  isSavingModInfo: boolean;
  onCloseBatchCrop: () => void;
  onCloseCropModal: () => void;
  removePreviewImage: (input: { folderPath: string; imagePath: string }) => Promise<unknown>;
  updateModInfo: (input: {
    folderPath: string;
    update: Partial<ModInfoUpdate>;
  }) => Promise<unknown>;
  refetchPreviewImages: () => Promise<unknown>;
}

export default function PreviewCropModals({
  queryClient,
  interactiveActivePath,
  images,
  dataUpdatedAt,
  modName,
  initialCrop,
  isBatchCropOpen,
  isCropModalOpen,
  isSavingModInfo,
  onCloseBatchCrop,
  onCloseCropModal,
  removePreviewImage,
  updateModInfo,
  refetchPreviewImages,
}: PreviewCropModalsProps) {
  const { t } = useTranslation(['preview']);

  const batchCropItems = useMemo(
    () =>
      images.map((path, idx) => ({
        id: path,
        label: `${idx + 1}. ${path.split(/[\\/]/).pop() ?? path}`,
        imageUrl: withImageRefreshKey(getFileUrl(path), dataUpdatedAt),
        targetAspectRatio: 1,
        initialCrop: idx === 0 ? (initialCrop ?? undefined) : undefined,
      })),
    [dataUpdatedAt, images, initialCrop],
  );

  const applySingleCropUpdate = async (update: Partial<ModInfoUpdate>) => {
    if (!interactiveActivePath) return;
    try {
      await updateModInfo({ folderPath: interactiveActivePath, update });
      void publishQueryScopes(queryClient, ['workspaceViewModel', 'folderStructure'], 'active');
      onCloseCropModal();
    } catch (error) {
      toast.error(formatAppError(error));
    }
  };

  return (
    <>
      <BatchCropQueueModal
        open={isBatchCropOpen}
        items={batchCropItems}
        onClose={onCloseBatchCrop}
        onApply={async (decisions) => {
          if (!interactiveActivePath) return;
          const primaryImage = images[0] ?? null;
          let deletedCount = 0;
          let failedCount = 0;
          let lastError: unknown = null;
          let primaryCropUpdate: ThumbnailCrop | null = null;

          for (const decision of decisions) {
            if (decision.status === 'deleted') {
              try {
                await removePreviewImage({
                  folderPath: interactiveActivePath,
                  imagePath: decision.id,
                });
                deletedCount += 1;
              } catch (error) {
                failedCount += 1;
                lastError = error;
              }
            } else if (
              decision.status === 'adjusted' &&
              primaryImage !== null &&
              decision.id === primaryImage
            ) {
              primaryCropUpdate = decision.crop;
            }
          }

          if (primaryCropUpdate) {
            try {
              await updateModInfo({
                folderPath: interactiveActivePath,
                update: { thumbnail_crop: primaryCropUpdate },
              });
            } catch (error) {
              failedCount += 1;
              lastError = error;
            }
          }

          if (deletedCount > 0 || primaryCropUpdate) {
            await refetchPreviewImages();
            void publishQueryScopes(
              queryClient,
              ['thumbnails', 'previewDetails', 'workspaceViewModel', 'folderStructure'],
              'active',
            );
          }

          if (failedCount > 0) {
            toast.warning(
              lastError
                ? formatAppError(lastError)
                : t('preview:errors.open_location_failed', { error: `${failedCount} failed` }),
            );
          }
        }}
      />

      <ThumbnailCropModal
        open={isCropModalOpen}
        imageUrl={images[0] ? withImageRefreshKey(getFileUrl(images[0]), dataUpdatedAt) : null}
        modName={modName}
        initialCrop={initialCrop}
        isSaving={isSavingModInfo}
        onSave={(crop) => applySingleCropUpdate({ thumbnail_crop: crop })}
        onReset={() => applySingleCropUpdate({ clear_thumbnail_crop: true })}
        onClose={onCloseCropModal}
      />
    </>
  );
}
