import { useEffect, useRef } from 'react';
import { RotateCcw } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import {
  ALL_CHANNELS_MASK,
  applyChannelMaskRgba,
  isDefaultChannelMask,
  type ChannelMask,
} from '../utils/textureChannels';

const CHANNELS: Array<{ key: keyof ChannelMask; label: string }> = [
  { key: 'r', label: 'R' },
  { key: 'g', label: 'G' },
  { key: 'b', label: 'B' },
  { key: 'a', label: 'A' },
];

export function TextureChannelControls({
  mask,
  onChange,
}: {
  mask: ChannelMask;
  onChange: (next: ChannelMask) => void;
}) {
  const { t } = useTranslation(['preview']);
  const isDefault = isDefaultChannelMask(mask);

  const toggle = (channel: keyof ChannelMask) => {
    onChange({ ...mask, [channel]: !mask[channel] });
  };

  return (
    <div
      className="flex items-center gap-1 rounded-lg border border-base-content/10 bg-base-100/90 p-1 shadow-md backdrop-blur"
      role="group"
      aria-label={t('preview:channels.filter_aria')}
    >
      {CHANNELS.map(({ key, label }) => {
        const active = mask[key];
        return (
          <button
            key={key}
            type="button"
            className={`btn btn-xs min-w-7 px-2 font-mono ${active ? 'btn-primary' : 'btn-ghost text-base-content/50'}`}
            aria-pressed={active}
            onClick={() => toggle(key)}
          >
            {label}
          </button>
        );
      })}
      {!isDefault && (
        <button
          type="button"
          className="btn btn-ghost btn-xs px-1.5"
          aria-label={t('preview:channels.reset_aria')}
          onClick={() => onChange(ALL_CHANNELS_MASK)}
        >
          <RotateCcw size={12} aria-hidden="true" />
        </button>
      )}
    </div>
  );
}

export function TextureChannelCanvas({
  src,
  alt,
  mask,
  onError,
  className,
}: {
  src: string;
  alt: string;
  mask: ChannelMask;
  onError: () => void;
  className?: string;
}) {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const sourceImageRef = useRef<HTMLImageElement | null>(null);
  const maskRef = useRef<ChannelMask>(mask);
  const onErrorRef = useRef(onError);

  useEffect(() => {
    maskRef.current = mask;
  }, [mask]);

  useEffect(() => {
    onErrorRef.current = onError;
  }, [onError]);

  useEffect(() => {
    let cancelled = false;
    const img = new Image();
    img.crossOrigin = 'anonymous';
    img.onload = () => {
      if (cancelled) return;
      sourceImageRef.current = img;
      drawMaskedImage(canvasRef.current, img, maskRef.current);
    };
    img.onerror = () => {
      if (!cancelled) onErrorRef.current();
    };
    img.src = src;

    return () => {
      cancelled = true;
    };
  }, [src]);

  useEffect(() => {
    if (!sourceImageRef.current) return;
    drawMaskedImage(canvasRef.current, sourceImageRef.current, mask);
  }, [mask]);

  return <canvas ref={canvasRef} role="img" aria-label={alt} className={className} />;
}

function drawMaskedImage(
  canvas: HTMLCanvasElement | null,
  image: HTMLImageElement,
  mask: ChannelMask,
) {
  if (!canvas || image.naturalWidth === 0 || image.naturalHeight === 0) return;
  canvas.width = image.naturalWidth;
  canvas.height = image.naturalHeight;
  const ctx = canvas.getContext('2d');
  if (!ctx) return;

  ctx.clearRect(0, 0, canvas.width, canvas.height);
  ctx.drawImage(image, 0, 0);
  if (isDefaultChannelMask(mask)) return;

  try {
    const frame = ctx.getImageData(0, 0, canvas.width, canvas.height);
    applyChannelMaskRgba(frame.data, mask);
    ctx.putImageData(frame, 0, 0);
  } catch (error) {
    console.warn('Could not read canvas pixels for RGBA channel filter:', error);
  }
}
