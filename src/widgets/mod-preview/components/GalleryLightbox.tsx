import { useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { useTranslation } from 'react-i18next';
import { ChevronLeft, ChevronRight, ImageOff, SlidersHorizontal, X } from 'lucide-react';
import { useDialogSync } from '../../../shared/lib/hooks/useDialogSync';
import { getFileUrl, withImageRefreshKey } from '../../../shared/lib/utils';
import {
  ALL_CHANNELS_MASK,
  isDefaultChannelMask,
  type ChannelMask,
} from '../utils/textureChannels';
import { TextureChannelCanvas, TextureChannelControls } from './TextureChannelInspector';

export function GalleryLightbox({
  activePath,
  imageRefreshKey = 0,
  imageCount,
  onClose,
  onPrev,
  onNext,
}: {
  activePath: string;
  imageRefreshKey?: number;
  imageCount: number;
  onClose: () => void;
  onPrev: () => void;
  onNext: () => void;
}) {
  const { t } = useTranslation(['preview', 'common']);
  const dialogRef = useRef<HTMLDialogElement>(null);
  const [failedKey, setFailedKey] = useState<string | null>(null);
  const [channelMask, setChannelMask] = useState<ChannelMask>(ALL_CHANNELS_MASK);
  const [showChannels, setShowChannels] = useState(false);

  useDialogSync(dialogRef, true);
  const currentKey = `${activePath}\0${imageRefreshKey}`;
  const resolvedUrl = withImageRefreshKey(getFileUrl(activePath), imageRefreshKey);
  const isBroken = !resolvedUrl || failedKey === currentKey;
  const isFiltered = !isDefaultChannelMask(channelMask);
  const showFilteredCanvas = !isBroken && isFiltered;

  useEffect(() => {
    setFailedKey((previous) => (previous === null || previous === currentKey ? previous : null));
  }, [currentKey]);

  useEffect(() => {
    setChannelMask(ALL_CHANNELS_MASK);
  }, [activePath]);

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
      ref={dialogRef}
      aria-modal="true"
      className="modal p-4"
      aria-label={t('preview:gallery.fullscreen')}
      onCancel={(event) => {
        event.preventDefault();
        onClose();
      }}
      onClose={onClose}
    >
      <div className="relative flex h-full w-full items-center justify-center">
        {isBroken ? (
          <div className="flex flex-col items-center gap-2 rounded-lg bg-base-100/90 p-8 text-base-content/55 shadow-2xl">
            <ImageOff size={36} aria-hidden="true" />
            <span className="text-sm">{t('preview:gallery.broken_image')}</span>
          </div>
        ) : showFilteredCanvas ? (
          <TextureChannelCanvas
            src={resolvedUrl}
            alt={t('preview:gallery.image_alt')}
            mask={channelMask}
            className="max-h-[calc(100vh-2rem)] max-w-full rounded-lg object-contain shadow-2xl"
            onError={() => setFailedKey(currentKey)}
          />
        ) : (
          <img
            src={resolvedUrl}
            alt={t('preview:gallery.image_alt')}
            className="max-h-[calc(100vh-2rem)] max-w-full rounded-lg object-contain shadow-2xl"
            onError={() => setFailedKey(currentKey)}
          />
        )}
        {!isBroken && (
          <div className="absolute bottom-3 left-1/2 flex -translate-x-1/2 items-center gap-2">
            {showChannels || isFiltered ? (
              <div className="flex items-center gap-1">
                <TextureChannelControls mask={channelMask} onChange={setChannelMask} />
                {!isFiltered && (
                  <button
                    type="button"
                    className="btn btn-circle btn-ghost btn-xs border border-base-content/10 bg-base-100/90 shadow-md backdrop-blur"
                    aria-label={t('common:actions.close')}
                    onClick={() => setShowChannels(false)}
                  >
                    <X size={12} aria-hidden="true" />
                  </button>
                )}
              </div>
            ) : (
              <button
                type="button"
                className="btn btn-xs gap-1.5 border border-base-content/10 bg-base-100/80 text-base-content/80 shadow-md backdrop-blur hover:bg-base-100 hover:text-base-content"
                aria-expanded={showChannels}
                aria-label={t('preview:channels.filter_aria')}
                onClick={() => setShowChannels(true)}
              >
                <SlidersHorizontal size={12} aria-hidden="true" />
                <span className="font-mono text-[10px]">{t('preview:channels.toggle_label')}</span>
              </button>
            )}
          </div>
        )}
        <button
          type="button"
          className="btn btn-circle btn-ghost btn-sm absolute right-2 top-2"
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
