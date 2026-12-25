import { useEffect, useMemo, useRef, useState } from 'react';
import {
  Check,
  ChevronLeft,
  ChevronRight,
  Crosshair,
  RotateCcw,
  SkipForward,
  Sparkles,
  Trash2,
  X,
} from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { formatAppError } from '@/shared/lib/appError';
import { buildThumbnailCropStyle } from '@/shared/lib/thumbnailCrop';
import { suggestSmartCropFromImage, type SmartCropMode } from '@/shared/lib/smartCrop';
import {
  DEFAULT_BATCH_CROP as DEFAULT_CROP,
  createInitialBatchDecisions,
  type BatchCropDecision,
  type BatchCropItem,
} from './batchCropQueueState';

export interface BatchCropQueueModalProps {
  open: boolean;
  items: BatchCropItem[];
  allowDelete?: boolean;
  onClose: () => void;
  onApply: (decisions: BatchCropDecision[]) => void | Promise<void>;
}

export function BatchCropQueueModal({
  open,
  items,
  allowDelete = true,
  onClose,
  onApply,
}: BatchCropQueueModalProps) {
  const { t } = useTranslation(['preview', 'common']);
  const [currentIndex, setCurrentIndex] = useState(0);
  const [decisions, setDecisions] = useState<Record<string, BatchCropDecision>>(() =>
    createInitialBatchDecisions(items),
  );
  const [imageLoaded, setImageLoaded] = useState(false);
  const [autoCropError, setAutoCropError] = useState<string | null>(null);
  const [applyError, setApplyError] = useState<string | null>(null);
  const [isApplying, setIsApplying] = useState(false);
  const imgRef = useRef<HTMLImageElement>(null);
  const wasOpenRef = useRef(false);
  const lastItemsKeyRef = useRef('');
  const itemsRef = useRef(items);
  const itemsKey = useMemo(() => items.map((item) => item.id).join('\0'), [items]);

  useEffect(() => {
    itemsRef.current = items;
  }, [items]);

  useEffect(() => {
    const justOpened = open && !wasOpenRef.current;
    const itemsChanged = itemsKey !== lastItemsKeyRef.current;
    wasOpenRef.current = open;
    if (!open) return;
    if (!justOpened && !itemsChanged) return;
    lastItemsKeyRef.current = itemsKey;
    setCurrentIndex(0);
    setDecisions(createInitialBatchDecisions(itemsRef.current));
    setImageLoaded(false);
    setAutoCropError(null);
    setApplyError(null);
  }, [open, itemsKey]);

  const currentItem = items[currentIndex] ?? null;
  const currentDecision = currentItem
    ? (decisions[currentItem.id] ?? { id: currentItem.id, status: 'pending', crop: DEFAULT_CROP })
    : null;

  // Lazy preload next item only.
  const nextImageUrl = items[currentIndex + 1]?.imageUrl ?? null;
  useEffect(() => {
    if (!open || !nextImageUrl) return;
    const preloader = new Image();
    preloader.src = nextImageUrl;
  }, [open, nextImageUrl]);

  const counts = useMemo(() => {
    let adjusted = 0;
    let skipped = 0;
    let deleted = 0;
    for (const d of Object.values(decisions)) {
      if (d.status === 'adjusted') adjusted += 1;
      else if (d.status === 'skipped') skipped += 1;
      else if (d.status === 'deleted' && allowDelete) deleted += 1;
    }
    return { adjusted, skipped, deleted };
  }, [decisions, allowDelete]);

  const updateCurrent = (patch: Partial<BatchCropDecision>) => {
    if (!currentItem) return;
    setDecisions((prev) => ({
      ...prev,
      [currentItem.id]: {
        ...(prev[currentItem.id] ?? { id: currentItem.id, status: 'pending', crop: DEFAULT_CROP }),
        ...patch,
      },
    }));
  };

  const applySmartCrop = (mode: SmartCropMode) => {
    const img = imgRef.current;
    if (!img || !currentItem || !imageLoaded || !img.complete || img.naturalWidth === 0) return;
    setAutoCropError(null);
    try {
      const nextCrop = suggestSmartCropFromImage(img, currentItem.targetAspectRatio, mode);
      updateCurrent({ crop: nextCrop, status: 'adjusted' });
    } catch {
      setAutoCropError(t('preview:crop.auto_unavailable'));
    }
  };

  const moveNext = () => {
    if (currentIndex < items.length - 1) {
      setCurrentIndex((idx) => idx + 1);
      setImageLoaded(false);
      setAutoCropError(null);
    }
  };

  const movePrev = () => {
    if (currentIndex > 0) {
      setCurrentIndex((idx) => idx - 1);
      setImageLoaded(false);
      setAutoCropError(null);
    }
  };

  const handleApplyAll = async () => {
    setIsApplying(true);
    setApplyError(null);
    try {
      await onApply(
        Object.values(decisions).filter(
          (d) => d.status === 'adjusted' || (allowDelete && d.status === 'deleted'),
        ),
      );
      onClose();
    } catch (error) {
      setApplyError(formatAppError(error));
    } finally {
      setIsApplying(false);
    }
  };

  if (!open || !currentItem || !currentDecision) return null;

  return (
    <dialog
      open
      className="modal modal-open"
      aria-modal="true"
      onCancel={(event) => {
        event.preventDefault();
        if (!isApplying) onClose();
      }}
    >
      <div className="modal-box max-w-5xl p-4 flex flex-col gap-3 max-h-[90vh]">
        <div className="flex items-center justify-between gap-2">
          <div className="min-w-0">
            <h3 className="text-base font-semibold truncate">{t('preview:batch_crop.title')}</h3>
            <p className="text-xs text-base-content/65">
              {t('preview:batch_crop.counter', {
                current: currentIndex + 1,
                total: items.length,
                adjusted: counts.adjusted,
                skipped: counts.skipped,
                deleted: counts.deleted,
              })}
            </p>
          </div>
          <button
            type="button"
            className="btn btn-ghost btn-sm btn-square"
            aria-label={t('common:actions.close')}
            disabled={isApplying}
            onClick={onClose}
          >
            <X className="size-4" />
          </button>
        </div>

        <div className="grid grid-cols-1 md:grid-cols-[220px_1fr] gap-3 min-h-0 flex-1 overflow-hidden">
          <div className="overflow-y-auto rounded-lg border border-base-300/70 p-1.5 space-y-1 max-h-[55vh]">
            {items.map((item, idx) => {
              const st = decisions[item.id]?.status ?? 'pending';
              return (
                <button
                  key={item.id}
                  type="button"
                  onClick={() => {
                    setCurrentIndex(idx);
                    setImageLoaded(false);
                    setAutoCropError(null);
                  }}
                  className={`flex w-full items-center justify-between gap-2 rounded px-2 py-1.5 text-left text-xs ${
                    idx === currentIndex
                      ? 'bg-primary/15 text-primary font-medium'
                      : 'hover:bg-base-200'
                  }`}
                >
                  <span className="truncate">{item.label}</span>
                  <span className="badge badge-xs shrink-0">
                    {t(`preview:batch_crop.status_${st}`, st)}
                  </span>
                </button>
              );
            })}
          </div>

          <div className="flex flex-col gap-2 min-w-0">
            <div className="relative flex items-center justify-center rounded-lg border border-base-300/70 bg-base-200/50 h-[44vh] overflow-hidden">
              <img
                ref={imgRef}
                src={currentItem.imageUrl}
                alt={currentItem.label}
                crossOrigin="anonymous"
                onLoad={() => setImageLoaded(true)}
                onError={() => setImageLoaded(false)}
                className="max-h-full max-w-full object-contain"
                style={buildThumbnailCropStyle(currentDecision.crop)}
              />
            </div>

            {autoCropError && <div className="text-xs text-error">{autoCropError}</div>}
            {applyError && (
              <div className="text-xs text-error" role="alert">
                {applyError}
              </div>
            )}

            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex flex-wrap items-center gap-1.5">
                <button
                  type="button"
                  className="btn btn-outline btn-xs"
                  disabled={!imageLoaded}
                  onClick={() => applySmartCrop('edge')}
                >
                  <Sparkles className="size-3.5" />
                  <span>{t('preview:crop.smart')}</span>
                </button>
                <button
                  type="button"
                  className="btn btn-outline btn-xs"
                  disabled={!imageLoaded}
                  onClick={() => applySmartCrop('entropy')}
                >
                  <span>{t('preview:crop.detail')}</span>
                </button>
                <button
                  type="button"
                  className="btn btn-outline btn-xs"
                  disabled={!imageLoaded}
                  onClick={() => applySmartCrop('center')}
                >
                  <Crosshair className="size-3.5" />
                  <span>{t('preview:crop.center')}</span>
                </button>
                <button
                  type="button"
                  className="btn btn-ghost btn-xs"
                  onClick={() =>
                    updateCurrent({
                      crop: currentItem.initialCrop ?? DEFAULT_CROP,
                      status: 'pending',
                    })
                  }
                >
                  <RotateCcw className="size-3.5" />
                  <span>{t('preview:batch_crop.reset')}</span>
                </button>
              </div>

              <div className="flex flex-wrap items-center gap-1.5">
                <button
                  type="button"
                  className="btn btn-ghost btn-xs"
                  onClick={() => {
                    updateCurrent({ status: 'skipped' });
                    moveNext();
                  }}
                >
                  <SkipForward className="size-3.5" />
                  <span>{t('preview:batch_crop.skip')}</span>
                </button>
                {allowDelete && (
                  <button
                    type="button"
                    className={`btn btn-xs ${
                      currentDecision.status === 'deleted' ? 'btn-warning' : 'btn-ghost text-error'
                    }`}
                    onClick={() =>
                      updateCurrent({
                        status: currentDecision.status === 'deleted' ? 'pending' : 'deleted',
                      })
                    }
                  >
                    <Trash2 className="size-3.5" />
                    <span>
                      {currentDecision.status === 'deleted'
                        ? t('preview:batch_crop.undo_delete')
                        : t('preview:batch_crop.delete')}
                    </span>
                  </button>
                )}
                <button
                  type="button"
                  className="btn btn-ghost btn-xs"
                  disabled={currentIndex === 0}
                  onClick={movePrev}
                >
                  <ChevronLeft className="size-3.5" />
                </button>
                <button
                  type="button"
                  className="btn btn-ghost btn-xs"
                  disabled={currentIndex >= items.length - 1}
                  onClick={moveNext}
                >
                  <ChevronRight className="size-3.5" />
                </button>
              </div>
            </div>
          </div>
        </div>

        <div className="modal-action mt-0">
          <button
            type="button"
            className="btn btn-ghost btn-sm"
            disabled={isApplying}
            onClick={onClose}
          >
            {t('common:actions.cancel')}
          </button>
          <button
            type="button"
            className="btn btn-primary btn-sm"
            disabled={isApplying || (counts.adjusted === 0 && counts.deleted === 0)}
            onClick={() => void handleApplyAll()}
          >
            <Check className="size-4" />
            <span>{t('preview:batch_crop.apply_all')}</span>
          </button>
        </div>
      </div>
      <form method="dialog" className="modal-backdrop">
        <button
          disabled={isApplying}
          onClick={() => {
            if (!isApplying) onClose();
          }}
        >
          {t('common:actions.close')}
        </button>
      </form>
    </dialog>
  );
}
