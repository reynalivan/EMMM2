import {
  type Dispatch,
  type SetStateAction,
  useEffect,
  useMemo,
  useRef,
  useState,
  forwardRef,
} from 'react';
import { useTranslation } from 'react-i18next';
import { useAppStore } from '@/app/store';
import {
  Box,
  ChevronLeft,
  ChevronRight,
  ImageIcon,
  ImagePlus,
  Loader2,
  Maximize2,
} from 'lucide-react';
import { getFileUrl, withImageRefreshKey } from '../../../shared/lib/utils';
import { preloadWebGpuEngine } from '@/features/mod-3d-viewer/@x/widgets';
import { extractSafeHttpsImageUrl } from '@/shared/lib/imageUrlClipboard';
import {
  ContextMenu,
  ContextMenuItem,
  ContextMenuSeparator,
} from '../../../shared/ui/components/ui/ContextMenu';
import { shouldLoadGalleryImage } from '../utils/previewPanelUtils';

import {
  buildGalleryMenuEntries,
  type GalleryMenuBuilderOptions,
  type GalleryVisibilityProps,
} from './galleryMenuItems';
import { GalleryActionMenu } from './GalleryActionMenu';
import { GalleryLightbox } from './GalleryLightbox';

interface GallerySectionProps extends GalleryVisibilityProps {
  images: string[];
  imageRefreshKey: number;
  currentImageIndex: number;
  isFetching: boolean;
  canEdit: boolean;
  isMutating: boolean;
  onPrev: () => void;
  onNext: () => void;
  onSelectIndex?: (index: number) => void;
  onPaste: () => void;
  onImport: () => void;
  onRequestRemoveCurrent: () => void;
  onRequestClearAll: () => void;
  onCropThumbnail?: () => void;
  onBatchCrop?: () => void;
  captureControl?: React.ReactNode;
  onDropFiles?: (files: FileList) => void;
  onDropImageUrl?: (imageUrl: string) => void;
  onOpenStudio3d?: () => void;
}

const GalleryMenuContent = (props: GalleryMenuBuilderOptions) => {
  const { t } = useTranslation(['preview']);
  const entries = buildGalleryMenuEntries(t, props);
  return (
    <>
      {entries.flatMap((entry) => {
        const item = (
          <ContextMenuItem
            key={entry.id}
            icon={entry.icon}
            onClick={entry.onSelect}
            disabled={entry.disabled}
          >
            {entry.label}
          </ContextMenuItem>
        );
        return entry.separatorBefore
          ? [<ContextMenuSeparator key={`${entry.id}-sep`} />, item]
          : [item];
      })}
    </>
  );
};

const GalleryTrigger = forwardRef<
  HTMLDivElement,
  {
    hasImages: boolean;
    images: string[];
    imageRefreshKey: number;
    boundedIndex: number;
    brokenPaths: Set<string>;
    onPrev: () => void;
    onNext: () => void;
    activePath: string | null;
    setBrokenPaths: Dispatch<SetStateAction<Set<string>>>;
    canEdit: boolean;
    isMutating: boolean;
    onOpenActionMenu: () => void;
    onOpenFullscreen: () => void;
    onSelectIndex?: (index: number) => void;
    onOpenStudio3d?: () => void;
  }
>(
  (
    {
      hasImages,
      images,
      imageRefreshKey,
      boundedIndex,
      brokenPaths,
      onPrev,
      onNext,
      activePath,
      setBrokenPaths,
      canEdit,
      isMutating,
      onOpenActionMenu,
      onOpenFullscreen,
      onSelectIndex,
      onOpenStudio3d,
    },
    ref,
  ) => {
    const { t } = useTranslation(['preview', 'common']);
    return (
      <div
        ref={ref}
        className="group relative aspect-square overflow-hidden rounded-lg border border-base-content/5 bg-base-300/50"
      >
        {!hasImages && (
          <div className="flex flex-col h-full items-center justify-center text-xs text-base-content/30 gap-2">
            <ImageIcon size={24} className="opacity-20" />
            <span>{t('preview:gallery.no_preview')}</span>
            <button
              type="button"
              className="btn btn-ghost btn-sm min-h-10 gap-2 whitespace-nowrap text-base-content/70 hover:text-base-content"
              disabled={!canEdit || isMutating}
              onClick={onOpenActionMenu}
            >
              <ImagePlus size={16} />
              {t('preview:gallery.add_preview_image')}
            </button>
          </div>
        )}

        {images
          .map((imagePath, index) => ({ imagePath, index }))
          .filter(({ index }) => shouldLoadGalleryImage(index, boundedIndex, images.length))
          .map(({ imagePath, index }) => {
            const isActive = index === boundedIndex;
            const isBroken = brokenPaths.has(imagePath);
            const imageUrl = imagePath
              ? withImageRefreshKey(getFileUrl(imagePath), imageRefreshKey)
              : null;

            return (
              <div
                key={imagePath}
                className={`absolute inset-0 transition-opacity ${isActive ? 'opacity-100' : 'pointer-events-none opacity-0'}`}
              >
                {!isBroken && imageUrl ? (
                  <img
                    src={imageUrl}
                    alt={t('preview:gallery.image_alt')}
                    className="h-full w-full object-cover object-top"
                    loading="lazy"
                    onError={() => {
                      setBrokenPaths((prev) => {
                        const next = new Set(prev);
                        next.add(imagePath);
                        return next;
                      });
                    }}
                  />
                ) : (
                  <div className="flex h-full items-center justify-center text-xs text-base-content/30 text-center px-4">
                    {t('preview:gallery.broken_image')}
                  </div>
                )}
              </div>
            );
          })}

        {images.length > 1 && (
          <div className="absolute left-2 right-2 top-1/2 flex -translate-y-1/2 justify-between">
            <button
              type="button"
              aria-label={t('common:actions.prev')}
              onClick={(e) => {
                e.stopPropagation(); // Prevent menu open on nav click
                onPrev();
              }}
              className="glass-surface btn btn-circle h-10 min-h-10 w-10 text-base-content shadow-sm hover:border-primary hover:bg-primary hover:text-primary-content"
            >
              <ChevronLeft size={18} />
            </button>
            <button
              type="button"
              aria-label={t('common:actions.next')}
              onClick={(e) => {
                e.stopPropagation();
                onNext();
              }}
              className="glass-surface btn btn-circle h-10 min-h-10 w-10 text-base-content shadow-sm hover:border-primary hover:bg-primary hover:text-primary-content"
            >
              <ChevronRight size={18} />
            </button>
          </div>
        )}

        {onOpenStudio3d && (
          <button
            type="button"
            className="glass-surface btn btn-xs absolute bottom-2 left-2 h-8 min-h-8 gap-1.5 rounded-full border-base-content/15 px-3 text-xs font-medium text-base-content shadow-sm hover:border-primary hover:bg-primary hover:text-white"
            onPointerEnter={() => preloadWebGpuEngine()}
            onFocus={() => preloadWebGpuEngine()}
            onClick={(e) => {
              e.stopPropagation();
              onOpenStudio3d();
            }}
            aria-label={t('preview:gallery.open_studio_3d')}
            title={t('preview:gallery.open_studio_3d')}
          >
            <Box size={13} aria-hidden="true" />
            <span>{t('preview:gallery.view_3d_short', '3D View')}</span>
          </button>
        )}

        {images.length > 1 && (
          <div className="glass-surface pointer-events-auto absolute bottom-2.5 left-1/2 flex h-6 -translate-x-1/2 items-center justify-center rounded-full px-2.5 shadow-sm">
            <div className="flex items-center gap-1 transition-opacity duration-150 group-hover:opacity-0">
              {galleryPageIndexes(boundedIndex, images.length).map((index, position) =>
                index === null ? (
                  <span
                    key={`ellipsis-${position}`}
                    className="w-2 text-center text-[10px] text-base-content/50"
                    aria-hidden="true"
                  >
                    …
                  </span>
                ) : (
                  <button
                    key={`${images[index]}-dot`}
                    type="button"
                    aria-label={t('preview:gallery.go_to_image', { index: index + 1 })}
                    aria-current={index === boundedIndex ? 'true' : undefined}
                    className="flex h-4 w-3 items-center justify-center focus-visible:outline-none"
                    onClick={(e) => {
                      e.stopPropagation();
                      onSelectIndex?.(index);
                    }}
                  >
                    <span
                      className={`h-1.5 w-1.5 rounded-full transition-colors ${
                        index === boundedIndex
                          ? 'bg-primary'
                          : 'bg-base-content/45 hover:bg-base-content/75'
                      }`}
                    />
                  </button>
                ),
              )}
            </div>
            <span className="pointer-events-none absolute inset-0 flex items-center justify-center text-[11px] font-medium tabular-nums text-base-content opacity-0 transition-opacity duration-150 group-hover:opacity-100">
              {`${boundedIndex + 1} / ${images.length}`}
            </span>
          </div>
        )}

        {activePath && (
          <button
            aria-label={t('preview:gallery.maximize_label')}
            className="glass-surface btn btn-circle absolute bottom-2 right-2 h-8 min-h-8 w-8 text-base-content shadow-sm hover:border-primary hover:bg-primary hover:text-white"
            title={t('preview:gallery.maximize_label')}
            onClick={(e) => {
              e.stopPropagation();
              onOpenFullscreen();
            }}
          >
            <Maximize2 size={13} />
          </button>
        )}
      </div>
    );
  },
);

GalleryTrigger.displayName = 'GalleryTrigger';

function galleryPageIndexes(current: number, total: number): Array<number | null> {
  if (total <= 7) return Array.from({ length: total }, (_, index) => index);
  if (current <= 3) return [0, 1, 2, 3, 4, null, total - 1];
  if (current >= total - 4) return [0, null, total - 5, total - 4, total - 3, total - 2, total - 1];
  return [0, null, current - 1, current, current + 1, null, total - 1];
}

export default function GallerySection({
  images,
  imageRefreshKey,
  currentImageIndex,
  isFetching,
  canEdit,
  isMutating,
  onPrev,
  onNext,
  onSelectIndex,
  onPaste,
  onImport,
  onRequestRemoveCurrent,
  onRequestClearAll,
  showHiddenImages,
  hasHiddenImages,
  currentImageHidden,
  hasVisibleImages,
  onToggleShowHidden,
  onRestoreCurrent,
  onSetAsThumbnail,
  onCropThumbnail,
  onBatchCrop,
  captureControl,
  onDropFiles,
  onDropImageUrl,
  onOpenStudio3d,
}: GallerySectionProps) {
  const { t } = useTranslation(['preview']);
  const hasImages = images.length > 0;
  const boundedIndex = Math.min(currentImageIndex, Math.max(images.length - 1, 0));
  const [brokenPaths, setBrokenPaths] = useState<Set<string>>(new Set());
  const touchStartXRef = useRef<number | null>(null);
  const [isActionMenuOpen, setIsActionMenuOpen] = useState(false);
  const [isFullscreenOpen, setIsFullscreenOpen] = useState(false);
  const [isDragOver, setIsDragOver] = useState(false);

  useEffect(() => {
    setBrokenPaths((previous) => (previous.size === 0 ? previous : new Set()));
  }, [imageRefreshKey]);

  const activePath = useMemo(() => {
    if (!hasImages) {
      return null;
    }
    return images[boundedIndex] || null;
  }, [hasImages, images, boundedIndex]);

  return (
    <div className="mb-3">
      <h3 className="sr-only">{t('preview:gallery.title')}</h3>

      <div className="relative">
        <ContextMenu
          content={
            <GalleryMenuContent
              canEdit={canEdit}
              isMutating={isMutating}
              hasImages={hasImages}
              activePath={activePath}
              onPaste={onPaste}
              onImport={onImport}
              onRequestRemoveCurrent={onRequestRemoveCurrent}
              onRequestClearAll={onRequestClearAll}
              showHiddenImages={showHiddenImages}
              hasHiddenImages={hasHiddenImages}
              currentImageHidden={currentImageHidden}
              hasVisibleImages={hasVisibleImages}
              onToggleShowHidden={onToggleShowHidden}
              onRestoreCurrent={onRestoreCurrent}
              onSetAsThumbnail={onSetAsThumbnail}
            />
          }
        >
          <div
            role="region"
            aria-label={t('preview:gallery.slider_label')}
            className={
              isDragOver ? 'rounded-lg ring-2 ring-primary/70 transition-shadow' : undefined
            }
            onDragOver={(event) => {
              if (!canEdit || isMutating) return;
              if (
                event.dataTransfer?.types?.includes('Files') ||
                event.dataTransfer?.types?.includes('text/uri-list') ||
                event.dataTransfer?.types?.includes('text/plain')
              ) {
                event.preventDefault();
                event.dataTransfer.dropEffect = 'copy';
                if (!isDragOver) setIsDragOver(true);
              }
            }}
            onDragLeave={() => {
              if (isDragOver) setIsDragOver(false);
            }}
            onDrop={(event) => {
              setIsDragOver(false);
              if (!canEdit || isMutating) return;
              const files = event.dataTransfer?.files;
              if (files && files.length > 0 && onDropFiles) {
                event.preventDefault();
                onDropFiles(files);
                return;
              }
              const droppedUri =
                event.dataTransfer?.getData('text/uri-list')?.trim() ||
                event.dataTransfer?.getData('text/plain')?.trim() ||
                '';
              const safeUrl = droppedUri ? extractSafeHttpsImageUrl(droppedUri) : null;
              if (safeUrl && onDropImageUrl) {
                event.preventDefault();
                onDropImageUrl(safeUrl);
              }
            }}
            onTouchStart={(event) => {
              touchStartXRef.current = event.changedTouches[0]?.clientX ?? null;
            }}
            onTouchEnd={(event) => {
              const startX = touchStartXRef.current;
              const endX = event.changedTouches[0]?.clientX ?? null;
              touchStartXRef.current = null;
              if (startX === null || endX === null || images.length <= 1) {
                return;
              }
              const delta = endX - startX;
              if (Math.abs(delta) < 30) {
                return;
              }
              if (delta > 0) {
                onPrev();
              } else {
                onNext();
              }
            }}
          >
            <GalleryTrigger
              hasImages={hasImages}
              images={images}
              imageRefreshKey={imageRefreshKey}
              boundedIndex={boundedIndex}
              brokenPaths={brokenPaths}
              onPrev={onPrev}
              onNext={onNext}
              activePath={activePath}
              setBrokenPaths={setBrokenPaths}
              canEdit={canEdit}
              isMutating={isMutating}
              onOpenActionMenu={() => setIsActionMenuOpen(true)}
              onOpenFullscreen={() => setIsFullscreenOpen(true)}
              onSelectIndex={onSelectIndex}
              onOpenStudio3d={onOpenStudio3d}
            />
          </div>
        </ContextMenu>
        <GalleryActionMenu
          canEdit={canEdit}
          isMutating={isMutating}
          hasImages={hasImages}
          activePath={activePath}
          isOpen={isActionMenuOpen}
          onOpenChange={setIsActionMenuOpen}
          onPaste={onPaste}
          onImport={onImport}
          onRequestRemoveCurrent={onRequestRemoveCurrent}
          onRequestClearAll={onRequestClearAll}
          showHiddenImages={showHiddenImages}
          hasHiddenImages={hasHiddenImages}
          currentImageHidden={currentImageHidden}
          hasVisibleImages={hasVisibleImages}
          onToggleShowHidden={onToggleShowHidden}
          onRestoreCurrent={onRestoreCurrent}
          onSetAsThumbnail={onSetAsThumbnail}
          onCropThumbnail={onCropThumbnail}
          onBatchCrop={images.length >= 2 ? onBatchCrop : undefined}
          onConfigureCaptureDir={() => {
            const store = useAppStore.getState();
            store.setSettingsTab('general');
            store.setWorkspaceView('settings');
          }}
        />
        {(isFetching || (canEdit && captureControl)) && (
          <div className="absolute left-2 top-2 z-10 flex items-center gap-1.5">
            {canEdit && captureControl}
            {isFetching && (
              <span className="glass-surface flex h-7 w-7 items-center justify-center rounded-full shadow-sm">
                <Loader2 size={13} className="animate-spin text-base-content/75" />
              </span>
            )}
          </div>
        )}
        {currentImageHidden && (
          <span className="pointer-events-none absolute left-2 top-11 rounded-md bg-base-100/90 px-2 py-1 text-xs text-base-content">
            {t('preview:gallery.hidden_image')}
          </span>
        )}
      </div>

      {isFullscreenOpen && activePath && (
        <GalleryLightbox
          activePath={activePath}
          imageRefreshKey={imageRefreshKey}
          imageCount={images.length}
          onClose={() => setIsFullscreenOpen(false)}
          onPrev={onPrev}
          onNext={onNext}
        />
      )}
    </div>
  );
}
