import { useEffect, useRef, useState } from 'react';
import { Crop, RotateCcw, Sparkles, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { ThumbnailCrop } from '@/shared/api/tauri/bindings';
import {
  buildThumbnailCropStyle,
  clampThumbnailCrop as clampCrop,
} from '@/shared/lib/thumbnailCrop';
import { suggestSmartCropFromImage, type SmartCropMode } from '@/shared/lib/smartCrop';

interface ThumbnailCropModalProps {
  open: boolean;
  imageUrl: string | null;
  modName: string;
  initialCrop: ThumbnailCrop | null | undefined;
  isSaving?: boolean;
  onSave: (crop: ThumbnailCrop) => Promise<void> | void;
  onReset: () => Promise<void> | void;
  onClose: () => void;
}

const DEFAULT_CROP: ThumbnailCrop = { x: 0.5, y: 0.5, scale: 1 };

export default function ThumbnailCropModal({
  open,
  imageUrl,
  modName,
  initialCrop,
  isSaving = false,
  onSave,
  onReset,
  onClose,
}: ThumbnailCropModalProps) {
  const { t } = useTranslation(['preview', 'common']);
  const [crop, setCrop] = useState<ThumbnailCrop>(() => clampCrop(initialCrop ?? DEFAULT_CROP));
  const [isDragging, setIsDragging] = useState(false);
  const dragStartRef = useRef<{
    pointerX: number;
    pointerY: number;
    cropX: number;
    cropY: number;
  } | null>(null);
  const previewBoxRef = useRef<HTMLDivElement>(null);
  const imgRef = useRef<HTMLImageElement>(null);
  const [imageLoaded, setImageLoaded] = useState(false);
  const [autoCropError, setAutoCropError] = useState<string | null>(null);

  useEffect(() => {
    setImageLoaded(false);
    setAutoCropError(null);
  }, [imageUrl, open]);

  const applyAutoCrop = (mode: SmartCropMode) => {
    setAutoCropError(null);
    if (mode === 'center') {
      setCrop(DEFAULT_CROP);
      return;
    }
    const img = imgRef.current;
    if (!img || !img.complete || img.naturalWidth === 0) {
      setAutoCropError(t('preview:crop.auto_unavailable'));
      return;
    }
    try {
      const suggested = suggestSmartCropFromImage(img, 1, mode);
      setCrop(suggested);
    } catch {
      setAutoCropError(t('preview:crop.auto_unavailable'));
    }
  };

  useEffect(() => {
    if (!open) return;
    setCrop(clampCrop(initialCrop ?? DEFAULT_CROP));
    setIsDragging(false);
    dragStartRef.current = null;
  }, [open, initialCrop]);

  if (!open) return null;

  const handlePointerDown = (event: React.PointerEvent<HTMLDivElement>) => {
    if (!previewBoxRef.current || isSaving) return;
    event.currentTarget.setPointerCapture(event.pointerId);
    setIsDragging(true);
    dragStartRef.current = {
      pointerX: event.clientX,
      pointerY: event.clientY,
      cropX: crop.x,
      cropY: crop.y,
    };
  };

  const handlePointerMove = (event: React.PointerEvent<HTMLDivElement>) => {
    if (!isDragging || !dragStartRef.current || !previewBoxRef.current) return;
    const rect = previewBoxRef.current.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return;
    const dx = (event.clientX - dragStartRef.current.pointerX) / rect.width;
    const dy = (event.clientY - dragStartRef.current.pointerY) / rect.height;
    setCrop((prev) =>
      clampCrop({
        ...prev,
        x: dragStartRef.current!.cropX - dx,
        y: dragStartRef.current!.cropY - dy,
      }),
    );
  };

  const handlePointerUp = () => {
    setIsDragging(false);
    dragStartRef.current = null;
  };

  return (
    <dialog
      open
      className="modal modal-open bg-overlay-mask"
      aria-modal="true"
      aria-labelledby="thumbnail-crop-title"
      onCancel={() => {
        if (!isSaving) onClose();
      }}
    >
      <div className="modal-box max-w-md border border-base-content/10 bg-base-100 p-5 shadow-none">
        <div className="flex items-center justify-between gap-3">
          <div className="flex items-center gap-2 min-w-0">
            <Crop size={16} className="shrink-0 text-primary" aria-hidden="true" />
            <h3 id="thumbnail-crop-title" className="truncate text-sm font-semibold">
              {t('preview:crop.title', { name: modName })}
            </h3>
          </div>
          <button
            type="button"
            className="btn btn-ghost btn-xs btn-square"
            disabled={isSaving}
            onClick={onClose}
            aria-label={t('common:actions.close')}
          >
            <X size={15} />
          </button>
        </div>

        <p className="mt-1 text-xs text-base-content/65">{t('preview:crop.description')}</p>

        <div className="mt-4 flex flex-col items-center gap-4">
          <div
            ref={previewBoxRef}
            role="presentation"
            onPointerDown={handlePointerDown}
            onPointerMove={handlePointerMove}
            onPointerUp={handlePointerUp}
            onPointerCancel={handlePointerUp}
            className="relative aspect-square w-52 cursor-grab overflow-hidden rounded-xl border border-base-content/15 bg-base-300 select-none active:cursor-grabbing"
          >
            {imageUrl ? (
              <img
                ref={imgRef}
                src={imageUrl}
                alt={modName}
                draggable={false}
                onLoad={() => setImageLoaded(true)}
                onError={() => {
                  setImageLoaded(false);
                  setAutoCropError(t('preview:crop.auto_unavailable'));
                }}
                className="h-full w-full object-cover"
                style={buildThumbnailCropStyle(crop)}
              />
            ) : (
              <div className="flex h-full items-center justify-center px-3 text-center text-xs text-base-content/50">
                {t('preview:gallery.no_preview')}
              </div>
            )}
          </div>

          {imageUrl && (
            <div className="w-full space-y-1">
              <div className="flex w-full items-center justify-center gap-1.5">
                <button
                  type="button"
                  className="btn btn-ghost btn-xs gap-1 border border-base-content/15"
                  disabled={isSaving || !imageLoaded}
                  onClick={() => applyAutoCrop('edge')}
                >
                  <Sparkles size={12} className="text-primary" aria-hidden="true" />
                  {t('preview:crop.auto_smart')}
                </button>
                <button
                  type="button"
                  className="btn btn-ghost btn-xs border border-base-content/15"
                  disabled={isSaving || !imageLoaded}
                  onClick={() => applyAutoCrop('entropy')}
                >
                  {t('preview:crop.auto_detail')}
                </button>
                <button
                  type="button"
                  className="btn btn-ghost btn-xs border border-base-content/15"
                  disabled={isSaving}
                  onClick={() => applyAutoCrop('center')}
                >
                  {t('preview:crop.auto_center')}
                </button>
              </div>
              {autoCropError && (
                <p className="text-center text-[11px] text-warning">{autoCropError}</p>
              )}
            </div>
          )}

          <div className="w-full space-y-2.5 text-xs">
            <label className="flex items-center justify-between gap-3">
              <span className="w-24 shrink-0 text-base-content/75">
                {t('preview:crop.focus_x')}
              </span>
              <input
                type="range"
                min={0}
                max={1}
                step={0.01}
                value={crop.x}
                disabled={isSaving}
                onChange={(e) =>
                  setCrop((prev) => clampCrop({ ...prev, x: Number(e.target.value) }))
                }
                className="range range-xs range-primary flex-1"
              />
              <span className="w-10 text-right font-mono tabular-nums">
                {Math.round(crop.x * 100)}%
              </span>
            </label>

            <label className="flex items-center justify-between gap-3">
              <span className="w-24 shrink-0 text-base-content/75">
                {t('preview:crop.focus_y')}
              </span>
              <input
                type="range"
                min={0}
                max={1}
                step={0.01}
                value={crop.y}
                disabled={isSaving}
                onChange={(e) =>
                  setCrop((prev) => clampCrop({ ...prev, y: Number(e.target.value) }))
                }
                className="range range-xs range-primary flex-1"
              />
              <span className="w-10 text-right font-mono tabular-nums">
                {Math.round(crop.y * 100)}%
              </span>
            </label>

            <label className="flex items-center justify-between gap-3">
              <span className="w-24 shrink-0 text-base-content/75">{t('preview:crop.zoom')}</span>
              <input
                type="range"
                min={1}
                max={4}
                step={0.05}
                value={crop.scale}
                disabled={isSaving}
                onChange={(e) =>
                  setCrop((prev) => clampCrop({ ...prev, scale: Number(e.target.value) }))
                }
                className="range range-xs range-primary flex-1"
              />
              <span className="w-10 text-right font-mono tabular-nums">
                {crop.scale.toFixed(2)}x
              </span>
            </label>
          </div>
        </div>

        <div className="modal-action mt-5 flex items-center justify-between">
          <button
            type="button"
            className="btn btn-ghost btn-sm gap-1.5"
            disabled={isSaving}
            onClick={() => {
              setCrop(DEFAULT_CROP);
              void onReset();
            }}
          >
            <RotateCcw size={13} />
            {t('preview:crop.reset')}
          </button>
          <div className="flex items-center gap-2">
            <button
              type="button"
              className="btn btn-ghost btn-sm"
              disabled={isSaving}
              onClick={onClose}
            >
              {t('common:actions.cancel')}
            </button>
            <button
              type="button"
              className="btn btn-primary btn-sm"
              disabled={isSaving}
              onClick={() => void onSave(crop)}
            >
              {t('preview:actions.save')}
            </button>
          </div>
        </div>
      </div>
      <form method="dialog" className="modal-backdrop">
        <button
          disabled={isSaving}
          onClick={() => {
            if (!isSaving) onClose();
          }}
        >
          {t('common:actions.close')}
        </button>
      </form>
    </dialog>
  );
}
