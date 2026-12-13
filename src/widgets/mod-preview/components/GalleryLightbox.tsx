import { useEffect } from 'react';
import { createPortal } from 'react-dom';
import { useTranslation } from 'react-i18next';
import { ChevronLeft, ChevronRight, X } from 'lucide-react';
import { getFileUrl } from '../../../shared/lib/utils';

export function GalleryLightbox({
  activePath,
  imageCount,
  onClose,
  onPrev,
  onNext,
}: {
  activePath: string;
  imageCount: number;
  onClose: () => void;
  onPrev: () => void;
  onNext: () => void;
}) {
  const { t } = useTranslation(['preview', 'common']);

  useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault();
        onClose();
      } else if (event.key === 'ArrowLeft') {
        event.preventDefault();
        onPrev();
      } else if (event.key === 'ArrowRight') {
        event.preventDefault();
        onNext();
      }
    };
    window.addEventListener('keydown', handleKeyDown);
    return () => window.removeEventListener('keydown', handleKeyDown);
  }, [onClose, onNext, onPrev]);

  return createPortal(
    <dialog
      open
      className="modal modal-open p-4"
      aria-label={t('preview:gallery.fullscreen')}
      onCancel={(event) => {
        event.preventDefault();
        onClose();
      }}
    >
      <div className="relative flex h-full w-full items-center justify-center">
        <img
          src={getFileUrl(activePath)}
          alt={t('preview:gallery.image_alt')}
          className="max-h-[calc(100vh-2rem)] max-w-full rounded-lg object-contain shadow-2xl"
        />
        <button
          type="button"
          className="btn btn-circle btn-sm absolute right-2 top-2"
          onClick={onClose}
          aria-label={t('common:actions.close')}
        >
          <X size={16} />
        </button>
        {imageCount > 1 && (
          <div className="absolute inset-x-2 top-1/2 flex -translate-y-1/2 justify-between">
            <button
              type="button"
              className="btn btn-circle"
              onClick={onPrev}
              aria-label={t('common:actions.prev')}
            >
              <ChevronLeft />
            </button>
            <button
              type="button"
              className="btn btn-circle"
              onClick={onNext}
              aria-label={t('common:actions.next')}
            >
              <ChevronRight />
            </button>
          </div>
        )}
      </div>
      <form method="dialog" className="modal-backdrop">
        <button type="button" onClick={onClose}>
          {t('common:actions.close')}
        </button>
      </form>
    </dialog>,
    document.body,
  );
}
