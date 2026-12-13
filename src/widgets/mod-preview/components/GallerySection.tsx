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
import {
  ChevronLeft,
  ChevronRight,
  ClipboardPaste,
  Box,
  Eye,
  EyeOff,
  ImageIcon,
  ImagePlus,
  Loader2,
  Maximize2,
} from 'lucide-react';
import { getFileUrl } from '../../../shared/lib/utils';
import {
  ContextMenu,
  ContextMenuItem,
  ContextMenuSeparator,
} from '../../../shared/ui/components/ui/ContextMenu';
import { shouldLoadGalleryImage } from '../utils/previewPanelUtils';

import { GalleryActionMenu, type GalleryVisibilityProps } from './GalleryActionMenu';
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
  modViewer?: {
    visible: boolean;
    actionLabel: string;
    tooltip: string;
    launch: () => Promise<void>;
  };
}

const GalleryMenuContent = ({
  canEdit,
  isMutating,
  hasImages,
  activePath,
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
}: {
  canEdit: boolean;
  isMutating: boolean;
  hasImages: boolean;
  activePath: string | null;
  onPaste: () => void;
  onImport: () => void;
  onRequestRemoveCurrent: () => void;
  onRequestClearAll: () => void;
} & GalleryVisibilityProps) => {
  const { t } = useTranslation(['preview']);
  return (
    <>
      <ContextMenuItem icon={ClipboardPaste} onClick={onPaste} disabled={!canEdit || isMutating}>
        {t('preview:gallery.menu.paste')}
      </ContextMenuItem>
      <ContextMenuItem icon={ImagePlus} onClick={onImport} disabled={!canEdit || isMutating}>
        {t('preview:gallery.menu.import')}
      </ContextMenuItem>
      <ContextMenuSeparator />
      <ContextMenuItem
        icon={showHiddenImages ? EyeOff : Eye}
        onClick={onToggleShowHidden}
        disabled={!hasHiddenImages && !showHiddenImages}
      >
        {t(
          showHiddenImages
            ? 'preview:gallery.menu.hide_hidden'
            : 'preview:gallery.menu.show_hidden',
        )}
      </ContextMenuItem>
      <ContextMenuItem
        icon={currentImageHidden ? Eye : EyeOff}
        onClick={currentImageHidden ? onRestoreCurrent : onRequestRemoveCurrent}
        disabled={!canEdit || !activePath || isMutating}
      >
        {t(
          currentImageHidden
            ? 'preview:gallery.menu.restore_current'
            : 'preview:gallery.menu.remove_current',
        )}
      </ContextMenuItem>
      <ContextMenuItem
        icon={EyeOff}
        onClick={onRequestClearAll}
        disabled={!canEdit || !hasImages || !hasVisibleImages || isMutating}
      >
        {t('preview:gallery.menu.clear_all')}
      </ContextMenuItem>
    </>
  );
};

const GalleryTrigger = forwardRef<
  HTMLDivElement,
  {
    hasImages: boolean;
    images: string[];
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
  }
>(
  (
    {
      hasImages,
      images,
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
            const imageUrl = imagePath ? getFileUrl(imagePath) : null;

            return (
              <div
                key={imagePath}
                className={`absolute inset-0 transition-opacity ${isActive ? 'opacity-100' : 'pointer-events-none opacity-0'}`}
              >
                {!isBroken && imageUrl ? (
                  <img
                    src={imageUrl}
                    alt={t('preview:gallery.image_alt')}
                    className="h-full w-full object-cover"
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

        {activePath && (
          <button
            aria-label={t('preview:gallery.maximize_label')}
            className="glass-surface btn btn-circle absolute bottom-2 right-2 h-10 min-h-10 w-10 text-base-content shadow-sm hover:border-primary hover:bg-primary hover:text-primary-content"
            title={t('preview:gallery.maximize_label')}
            onClick={(e) => {
              e.stopPropagation();
              onOpenFullscreen();
            }}
          >
            <Maximize2 size={14} />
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
  modViewer,
}: GallerySectionProps) {
  const { t } = useTranslation(['preview']);
  const hasImages = images.length > 0;
  const boundedIndex = Math.min(currentImageIndex, Math.max(images.length - 1, 0));
  const [brokenPaths, setBrokenPaths] = useState<Set<string>>(new Set());
  const touchStartXRef = useRef<number | null>(null);
  const [isActionMenuOpen, setIsActionMenuOpen] = useState(false);
  const [isFullscreenOpen, setIsFullscreenOpen] = useState(false);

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
    <div className="mb-5">
      <div className="mb-2 flex items-center justify-between">
        <h3 className="text-sm font-semibold text-base-content/80">{t('preview:gallery.title')}</h3>
        <div className="flex items-center gap-2 text-xs tabular-nums text-base-content/45">
          {isFetching && <Loader2 size={14} className="animate-spin" />}
          <span>{hasImages ? `${boundedIndex + 1} / ${images.length}` : '0 / 0'}</span>
        </div>
      </div>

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
            />
          }
        >
          <div
            role="region"
            aria-label={t('preview:gallery.slider_label')}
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
        />
        {currentImageHidden && (
          <span className="pointer-events-none absolute bottom-2 left-2 rounded-md bg-base-100/90 px-2 py-1 text-xs text-base-content">
            {t('preview:gallery.hidden_image')}
          </span>
        )}
      </div>

      {images.length > 1 && (
        <div className="mt-2 flex items-center justify-center gap-1">
          {galleryPageIndexes(boundedIndex, images.length).map((index, position) =>
            index === null ? (
              <span
                key={`ellipsis-${position}`}
                className="w-3 text-center text-sm text-base-content/40"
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
                className="group flex h-7 w-7 items-center justify-center rounded-full focus-visible:outline-none"
                onClick={() => onSelectIndex?.(index)}
              >
                <span
                  className={`h-2 w-2 rounded-full transition-colors ${
                    index === boundedIndex
                      ? 'bg-primary'
                      : 'bg-base-content/30 group-hover:bg-base-content/50'
                  }`}
                />
              </button>
            ),
          )}
        </div>
      )}
      {modViewer?.visible && (
        <button
          type="button"
          className="btn btn-outline btn-sm mt-2 w-full gap-2"
          aria-label={modViewer.actionLabel}
          title={modViewer.tooltip}
          onClick={() => void modViewer.launch()}
        >
          <Box size={15} />
          {t('preview:gallery.view_3d')}
        </button>
      )}
      {isFullscreenOpen && activePath && (
        <GalleryLightbox
          activePath={activePath}
          imageCount={images.length}
          onClose={() => setIsFullscreenOpen(false)}
          onPrev={onPrev}
          onNext={onNext}
        />
      )}
    </div>
  );
}
