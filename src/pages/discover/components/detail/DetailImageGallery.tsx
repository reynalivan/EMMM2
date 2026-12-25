import { useCallback, useEffect, useState } from 'react';
import { ChevronLeft, ChevronRight, ImageOff, Maximize2, X, ZoomIn, ZoomOut } from 'lucide-react';
import { useTranslation } from 'react-i18next';

interface DetailImageGalleryProps {
  images: string[];
  activeImageIdx: number;
  failedImages: Record<string, boolean>;
  altText: string;
  onSelectImage: (index: number) => void;
  onImageError: (src: string) => void;
  onLightboxChange?: (open: boolean) => void;
}

export function DetailImageGallery({
  images,
  activeImageIdx,
  failedImages,
  altText,
  onSelectImage,
  onImageError,
  onLightboxChange,
}: DetailImageGalleryProps) {
  const { t } = useTranslation('discover');
  const [lightboxOpen, setLightboxOpen] = useState(false);
  const [zoomed, setZoomed] = useState(false);

  const openLightbox = () => {
    setZoomed(false);
    setLightboxOpen(true);
    onLightboxChange?.(true);
  };

  const closeLightbox = useCallback(() => {
    setLightboxOpen(false);
    setZoomed(false);
    onLightboxChange?.(false);
  }, [onLightboxChange]);

  useEffect(() => {
    if (!lightboxOpen) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        closeLightbox();
      }
    };
    window.addEventListener('keydown', onKeyDown, true);
    return () => window.removeEventListener('keydown', onKeyDown, true);
  }, [lightboxOpen, closeLightbox]);

  if (images.length === 0) return null;

  const clampedIdx = Math.min(activeImageIdx, images.length - 1);
  const currentSrc = images[clampedIdx];
  const canPreview = Boolean(currentSrc && !failedImages[currentSrc]);

  return (
    <div className="space-y-2.5">
      <div className="relative aspect-video w-full overflow-hidden rounded-xl border border-base-content/10 bg-base-200">
        {canPreview && currentSrc ? (
          <>
            <button
              type="button"
              onClick={openLightbox}
              aria-label={t('detail.open_lightbox')}
              className="group relative block h-full w-full cursor-zoom-in focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary"
            >
              <img
                src={currentSrc}
                alt={altText}
                onError={() => onImageError(currentSrc)}
                className="h-full w-full object-contain"
              />
              <span className="pointer-events-none absolute bottom-2.5 right-2.5 inline-flex items-center gap-1 rounded-md bg-base-100/85 px-2 py-1 text-[11px] font-medium text-base-content opacity-0 transition-opacity duration-150 group-hover:opacity-100 group-focus-visible:opacity-100 backdrop-blur-sm">
                <Maximize2 className="h-3 w-3 text-primary" aria-hidden="true" />
                <span>{t('detail.zoom_preview')}</span>
              </span>
            </button>
          </>
        ) : (
          <div className="flex h-full w-full flex-col items-center justify-center gap-2 text-base-content/50">
            <ImageOff className="h-7 w-7" aria-hidden="true" />
            <span className="text-xs">{t('detail.image_unavailable')}</span>
          </div>
        )}

        {images.length > 1 && (
          <>
            <button
              type="button"
              aria-label={t('detail.prev_image')}
              onClick={(e) => {
                e.stopPropagation();
                onSelectImage((clampedIdx - 1 + images.length) % images.length);
              }}
              className="btn btn-circle btn-sm absolute left-3 top-1/2 -translate-y-1/2 bg-base-100/80"
            >
              <ChevronLeft className="h-4 w-4" aria-hidden="true" />
            </button>
            <button
              type="button"
              aria-label={t('detail.next_image')}
              onClick={(e) => {
                e.stopPropagation();
                onSelectImage((clampedIdx + 1) % images.length);
              }}
              className="btn btn-circle btn-sm absolute right-3 top-1/2 -translate-y-1/2 bg-base-100/80"
            >
              <ChevronRight className="h-4 w-4" aria-hidden="true" />
            </button>
          </>
        )}
      </div>

      {images.length > 1 && (
        <div className="flex gap-2 overflow-x-auto pb-1">
          {images.map((src, idx) => (
            <button
              key={`${src}-${idx}`}
              type="button"
              onClick={() => onSelectImage(idx)}
              className={`relative h-14 w-24 shrink-0 overflow-hidden rounded-lg border transition-[opacity,border-color] duration-150 ${
                idx === clampedIdx
                  ? 'border-primary ring-1 ring-primary/40'
                  : 'border-base-content/10 opacity-60 hover:opacity-100'
              }`}
            >
              {!failedImages[src] ? (
                <img
                  src={src}
                  alt=""
                  loading="lazy"
                  onError={() => onImageError(src)}
                  className="h-full w-full object-cover"
                />
              ) : (
                <span className="flex h-full w-full items-center justify-center bg-base-200 text-base-content/45">
                  <ImageOff className="h-3.5 w-3.5" aria-hidden="true" />
                </span>
              )}
            </button>
          ))}
        </div>
      )}

      {lightboxOpen && canPreview && currentSrc && (
        <dialog
          open
          aria-modal="true"
          aria-label={altText}
          onClick={(e) => {
            e.stopPropagation();
            closeLightbox();
          }}
          onCancel={(e) => {
            e.preventDefault();
            e.stopPropagation();
            closeLightbox();
          }}
          className="modal modal-open bg-overlay-mask z-10001 backdrop-blur-sm"
        >
          <div
            onClick={(e) => e.stopPropagation()}
            className="relative flex max-h-[94vh] max-w-[94vw] flex-col items-center gap-3 p-2"
          >
            <div className="flex w-full items-center justify-between gap-3 rounded-xl border border-base-content/15 bg-base-200/95 px-3 py-2 text-xs text-base-content">
              <span className="font-mono tabular-nums text-base-content/75">
                {clampedIdx + 1} / {images.length}
              </span>
              <div className="flex items-center gap-1.5">
                <button
                  type="button"
                  onClick={() => setZoomed((z) => !z)}
                  className="btn btn-ghost btn-xs gap-1"
                >
                  {zoomed ? (
                    <>
                      <ZoomOut className="h-3.5 w-3.5" aria-hidden="true" />
                      <span>{t('detail.zoom_fit')}</span>
                    </>
                  ) : (
                    <>
                      <ZoomIn className="h-3.5 w-3.5" aria-hidden="true" />
                      <span>{t('detail.zoom_actual')}</span>
                    </>
                  )}
                </button>
                <button
                  type="button"
                  onClick={closeLightbox}
                  aria-label={t('detail.close')}
                  className="btn btn-ghost btn-xs btn-square border border-base-content/10"
                >
                  <X className="h-3.5 w-3.5" aria-hidden="true" />
                </button>
              </div>
            </div>

            <div className="relative flex max-h-[84vh] max-w-[92vw] items-center justify-center overflow-auto rounded-xl border border-base-content/15 bg-base-100">
              <img
                src={currentSrc}
                alt={altText}
                onClick={() => setZoomed((z) => !z)}
                className={
                  zoomed
                    ? 'max-w-none cursor-zoom-out select-none'
                    : 'max-h-[82vh] max-w-[90vw] cursor-zoom-in object-contain select-none'
                }
              />

              {images.length > 1 && (
                <>
                  <button
                    type="button"
                    aria-label={t('detail.prev_image')}
                    onClick={() => onSelectImage((clampedIdx - 1 + images.length) % images.length)}
                    className="btn btn-circle btn-sm absolute left-3 top-1/2 -translate-y-1/2 bg-base-100/85"
                  >
                    <ChevronLeft className="h-4 w-4" aria-hidden="true" />
                  </button>
                  <button
                    type="button"
                    aria-label={t('detail.next_image')}
                    onClick={() => onSelectImage((clampedIdx + 1) % images.length)}
                    className="btn btn-circle btn-sm absolute right-3 top-1/2 -translate-y-1/2 bg-base-100/85"
                  >
                    <ChevronRight className="h-4 w-4" aria-hidden="true" />
                  </button>
                </>
              )}
            </div>
          </div>
        </dialog>
      )}
    </div>
  );
}
