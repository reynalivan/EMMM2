import { useRef, type PointerEvent } from 'react';
import { ArrowDown, ArrowLeft, ArrowRight, ArrowUp, RotateCcw } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type {
  KeyViewerAspectRatio,
  KeyViewerOverlayPosition,
  KeyViewerOverlayTheme,
  KeyViewerRenderMode,
} from '@/shared/api/tauri/bindings.gen';
import {
  clampPercent,
  computePreviewBoxPercent,
  computeStatusBannerPercent,
  KEYVIEWER_THEME_PREVIEW_STYLES,
} from '../../utils/keyViewerLayoutMath';

interface KeyViewerPositionCanvasProps {
  position: KeyViewerOverlayPosition;
  aspectRatio: KeyViewerAspectRatio;
  widthPct: number;
  offsetXPct: number;
  offsetYPct: number;
  scalePct?: number;
  bgOpacityPct?: number;
  overlayTheme?: KeyViewerOverlayTheme;
  renderMode?: KeyViewerRenderMode;
  toggleKey?: string;
  showStatusBanner?: boolean;
  disabled?: boolean;
  onPositionPresetChange?: (nextPosition: KeyViewerOverlayPosition) => void;
  onOffsetChange: (nextX: number, nextY: number) => void;
  onResetOffsets: () => void;
}

const SAMPLE_KEY_Z = 'Z';
const SAMPLE_KEY_SHIFT = 'Shift';
const SAMPLE_KEY_C = 'C';
const SAMPLE_LABEL_TAIL = 'Tail';
const SAMPLE_LABEL_OUTFIT = 'Outfit';
const SAMPLE_LABEL_TOGGLE = 'Toggle';

const CANVAS_ASPECT_CLASS: Record<KeyViewerAspectRatio, string> = {
  standard_16x9: 'aspect-video',
  ultrawide_21x9: 'aspect-[21/9]',
  compact_16x10: 'aspect-[16/10]',
};

const POSITION_PRESETS: Array<{ value: KeyViewerOverlayPosition; short: string }> = [
  { value: 'top_left', short: 'TL' },
  { value: 'top_right', short: 'TR' },
  { value: 'bottom_left', short: 'BL' },
  { value: 'bottom_right', short: 'BR' },
];

export function KeyViewerPositionCanvas({
  position,
  aspectRatio,
  widthPct,
  offsetXPct,
  offsetYPct,
  scalePct = 92,
  bgOpacityPct = 92,
  overlayTheme = 'dark_glass',
  renderMode = 'text_only',
  toggleKey = 'F7',
  showStatusBanner = false,
  disabled,
  onPositionPresetChange,
  onOffsetChange,
  onResetOffsets,
}: KeyViewerPositionCanvasProps) {
  const alpha = clampPercent(bgOpacityPct, 35, 98) / 100;
  const themeStyle =
    KEYVIEWER_THEME_PREVIEW_STYLES[overlayTheme] ?? KEYVIEWER_THEME_PREVIEW_STYLES.dark_glass;
  const { t } = useTranslation(['settings']);
  const canvasRef = useRef<HTMLDivElement | null>(null);
  const dragStateRef = useRef<{
    pointerId: number;
    startClientX: number;
    startClientY: number;
    startOffsetX: number;
    startOffsetY: number;
  } | null>(null);

  const box = computePreviewBoxPercent({
    position,
    aspectRatio,
    widthPct,
    offsetXPct,
    offsetYPct,
  });
  const statusBanner = showStatusBanner
    ? computeStatusBannerPercent({
        position,
        aspectRatio,
        widthPct,
        offsetXPct,
        offsetYPct,
      })
    : null;
  const isCardMode = renderMode === 'card_image';
  const isCustomOffset = offsetXPct !== 0 || offsetYPct !== 0;
  const clampedScaleRatio = clampPercent(scalePct, 75, 140) / 92;

  const nudge = (deltaX: number, deltaY: number) => {
    if (disabled) return;
    onOffsetChange(
      clampPercent(offsetXPct + deltaX, -40, 40),
      clampPercent(offsetYPct + deltaY, -40, 40),
    );
  };

  const handlePointerDown = (event: PointerEvent<HTMLButtonElement>) => {
    if (disabled) return;
    dragStateRef.current = {
      pointerId: event.pointerId,
      startClientX: event.clientX,
      startClientY: event.clientY,
      startOffsetX: offsetXPct,
      startOffsetY: offsetYPct,
    };
    event.currentTarget.setPointerCapture?.(event.pointerId);
  };

  const handlePointerMove = (event: PointerEvent<HTMLButtonElement>) => {
    const drag = dragStateRef.current;
    const canvas = canvasRef.current;
    if (!drag || !canvas || drag.pointerId !== event.pointerId) return;

    const rect = canvas.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return;

    const deltaPctX = Math.round(((event.clientX - drag.startClientX) / rect.width) * 200);
    const deltaPctY = Math.round((-(event.clientY - drag.startClientY) / rect.height) * 200);
    onOffsetChange(
      clampPercent(drag.startOffsetX + deltaPctX, -40, 40),
      clampPercent(drag.startOffsetY + deltaPctY, -40, 40),
    );
  };

  const handlePointerEnd = (event: PointerEvent<HTMLButtonElement>) => {
    if (dragStateRef.current?.pointerId === event.pointerId) {
      dragStateRef.current = null;
    }
  };

  const positionStatusLabel = isCustomOffset
    ? 'Custom'
    : t(`settings:hotkeys.overlay_positions.${position}`);

  return (
    <div className="rounded-xl border border-base-content/10 bg-base-200/25 p-4">
      <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2">
          <p className="text-sm font-medium text-base-content">
            {t('settings:hotkeys.overlay_position_preview')}
          </p>
          <span
            className={`badge badge-xs ${isCardMode ? 'badge-secondary' : 'badge-ghost'}`}
            data-testid="keyviewer-preview-mode-badge"
          >
            {isCardMode
              ? t('settings:hotkeys.render_modes.card_image')
              : t('settings:hotkeys.render_modes.text_only')}
          </span>
        </div>
        <p className="text-xs text-base-content/55">
          {t('settings:hotkeys.overlay_position_preview_hint')}
        </p>
      </div>

      <div className="grid grid-cols-1 items-center gap-4 md:grid-cols-[minmax(0,1fr)_12.5rem]">
        <div
          ref={canvasRef}
          data-testid="keyviewer-position-canvas"
          className={`relative w-full overflow-hidden rounded-lg border border-base-content/15 bg-base-300/60 ${CANVAS_ASPECT_CLASS[aspectRatio]}`}
        >
          <div className="pointer-events-none absolute inset-x-0 top-1/2 border-t border-dashed border-base-content/10" />
          <div className="pointer-events-none absolute inset-y-0 left-1/2 border-l border-dashed border-base-content/10" />

          {statusBanner && (
            <div
              data-testid="keyviewer-status-banner-preview"
              aria-hidden="true"
              style={{
                left: `${statusBanner.leftPct.toFixed(2)}%`,
                top: `${statusBanner.topPct.toFixed(2)}%`,
                width: `${statusBanner.widthPct.toFixed(2)}%`,
                height: `${statusBanner.heightPct.toFixed(2)}%`,
              }}
              className="pointer-events-none absolute flex items-center rounded border border-dashed border-info/55 bg-info/10 px-1.5 py-0.5"
            >
              <span className="truncate font-mono text-[8px] text-info/80">
                {t('settings:hotkeys.overlay_sample_status')}
              </span>
            </div>
          )}

          <button
            type="button"
            data-testid="keyviewer-position-box"
            disabled={disabled}
            onPointerDown={handlePointerDown}
            onPointerMove={handlePointerMove}
            onPointerUp={handlePointerEnd}
            onPointerCancel={handlePointerEnd}
            style={{
              left: `${box.leftPct.toFixed(2)}%`,
              top: `${box.topPct.toFixed(2)}%`,
              width: `${box.widthPct.toFixed(2)}%`,
              height: `${box.heightPct.toFixed(2)}%`,
              fontSize: `${(10 * clampedScaleRatio).toFixed(1)}px`,
              backgroundColor: `rgba(${themeStyle.bgRgb}, ${alpha.toFixed(2)})`,
              borderColor: themeStyle.borderColor,
            }}
            className={`touch-action-none absolute flex cursor-grab flex-col justify-center border text-left shadow-sm active:cursor-grabbing disabled:cursor-not-allowed disabled:opacity-50 ${
              isCardMode ? 'rounded-xl px-2 py-1.5 backdrop-blur-xs' : 'rounded px-2 py-1'
            }`}
            aria-label={t('settings:hotkeys.overlay_position_preview')}
          >
            {isCardMode ? (
              <div
                data-testid="keyviewer-card-canvas-sample"
                className="flex h-full w-full flex-col justify-between overflow-hidden"
              >
                <div
                  className="truncate border-b pb-0.5 text-[9px] font-bold"
                  style={{
                    color: themeStyle.titleColor,
                    borderColor: themeStyle.borderColor,
                  }}
                >
                  {t('settings:hotkeys.overlay_sample_title')}
                </div>
                <div className="my-0.5 space-y-0.5">
                  <div className="flex items-center gap-1 text-[8px]">
                    <span className="inline-flex min-w-3.5 items-center justify-center rounded border border-b-2 border-white/25 bg-base-300/80 px-1 font-mono font-bold text-base-content">
                      {SAMPLE_KEY_Z}
                    </span>
                    <span className="truncate" style={{ color: themeStyle.textColor }}>
                      {SAMPLE_LABEL_TAIL}
                    </span>
                  </div>
                  <div className="flex items-center gap-1 text-[8px]">
                    <span className="inline-flex items-center rounded border border-info/50 bg-info/25 px-1 font-mono font-semibold text-info">
                      {SAMPLE_KEY_SHIFT}
                    </span>
                    <span className="inline-flex min-w-3.5 items-center justify-center rounded border border-b-2 border-white/25 bg-base-300/80 px-1 font-mono font-bold text-base-content">
                      {SAMPLE_KEY_C}
                    </span>
                    <span className="truncate" style={{ color: themeStyle.textColor }}>
                      {SAMPLE_LABEL_OUTFIT}
                    </span>
                  </div>
                </div>
                <div
                  className="flex items-center justify-between border-t pt-0.5 text-[7px]"
                  style={{ borderColor: themeStyle.borderColor, color: themeStyle.textColor }}
                >
                  <span className="inline-flex items-center gap-0.5 opacity-80">
                    <span className="rounded border border-white/20 bg-base-300/70 px-1 font-mono font-bold text-base-content">
                      {toggleKey}
                    </span>
                    <span>{SAMPLE_LABEL_TOGGLE}</span>
                  </span>
                  <span className="inline-flex items-center gap-0.5" aria-hidden="true">
                    <span className="h-1 w-1 rounded-full bg-info" />
                    <span className="h-1 w-1 rounded-full bg-base-content/30" />
                  </span>
                </div>
              </div>
            ) : (
              <>
                <span
                  className="truncate font-mono text-[10px] font-semibold"
                  style={{ color: themeStyle.titleColor }}
                >
                  {t('settings:hotkeys.overlay_sample_title')}
                </span>
                <span
                  className="truncate font-mono text-[9px]"
                  style={{ color: themeStyle.textColor }}
                >
                  {t('settings:hotkeys.overlay_sample_binding')}
                </span>
              </>
            )}
          </button>
        </div>

        <div className="space-y-3">
          <div className="space-y-1.5">
            <p className="text-[11px] font-medium uppercase tracking-wide text-base-content/55">
              {t('settings:hotkeys.overlay_position')}
            </p>
            <div
              role="group"
              aria-label={t('settings:hotkeys.overlay_position')}
              className="grid grid-cols-2 gap-1.5"
            >
              {POSITION_PRESETS.map((preset) => {
                const selected = !isCustomOffset && position === preset.value;
                return (
                  <button
                    key={preset.value}
                    type="button"
                    disabled={disabled || !onPositionPresetChange}
                    aria-pressed={selected}
                    onClick={() => onPositionPresetChange?.(preset.value)}
                    className={`btn btn-xs h-8 justify-start rounded-md border font-medium ${
                      selected
                        ? 'border-primary bg-primary/15 text-base-content'
                        : 'border-base-content/15 bg-base-100/60 text-base-content/75 hover:border-base-content/30'
                    }`}
                  >
                    <span className="font-mono text-[10px] opacity-60">{preset.short}</span>
                    <span className="truncate text-[11px]">
                      {t(`settings:hotkeys.overlay_positions.${preset.value}`)}
                    </span>
                  </button>
                );
              })}
            </div>
          </div>

          <div className="space-y-1.5 border-t border-base-content/10 pt-2.5">
            <p className="text-[11px] font-medium uppercase tracking-wide text-base-content/55">
              {t('settings:hotkeys.overlay_nudge', 'Nudge')}
            </p>
            <div className="flex items-center justify-between gap-1 rounded-md border border-base-content/10 bg-base-100/50 p-1">
              <button
                type="button"
                className="btn btn-ghost btn-xs btn-square"
                onClick={() => nudge(-5, 0)}
                disabled={disabled || offsetXPct <= -40}
                aria-label={t('settings:hotkeys.overlay_nudge_left')}
              >
                <ArrowLeft size={13} />
              </button>
              <button
                type="button"
                className="btn btn-ghost btn-xs btn-square"
                onClick={() => nudge(0, 5)}
                disabled={disabled || offsetYPct >= 40}
                aria-label={t('settings:hotkeys.overlay_nudge_up')}
              >
                <ArrowUp size={13} />
              </button>
              <button
                type="button"
                className="btn btn-ghost btn-xs btn-square"
                onClick={() => nudge(0, -5)}
                disabled={disabled || offsetYPct <= -40}
                aria-label={t('settings:hotkeys.overlay_nudge_down')}
              >
                <ArrowDown size={13} />
              </button>
              <button
                type="button"
                className="btn btn-ghost btn-xs btn-square"
                onClick={() => nudge(5, 0)}
                disabled={disabled || offsetXPct >= 40}
                aria-label={t('settings:hotkeys.overlay_nudge_right')}
              >
                <ArrowRight size={13} />
              </button>
            </div>
          </div>
        </div>
      </div>

      <div className="mt-3 flex flex-wrap items-center justify-between gap-2 border-t border-base-content/10 pt-2.5 text-xs">
        <div className="flex items-center gap-1.5">
          <span className="font-mono text-[11px] text-base-content/75">
            {t('settings:hotkeys.overlay_offset_readout', { x: offsetXPct, y: offsetYPct })}
          </span>
          {isCustomOffset && (
            <button
              type="button"
              className="btn btn-ghost btn-xs h-6 gap-1 px-1.5 text-base-content/70 hover:text-base-content"
              onClick={onResetOffsets}
              disabled={disabled}
              aria-label={t('settings:hotkeys.overlay_offset_reset')}
              title={t('settings:hotkeys.overlay_offset_reset')}
            >
              <RotateCcw size={11} />
              {t('settings:general.comfort.reset', 'Reset')}
            </button>
          )}
        </div>
        <div className="flex items-center gap-1.5">
          <span className="text-[11px] text-base-content/55">
            {t('settings:hotkeys.overlay_position')}:
          </span>
          <span
            data-testid="keyviewer-position-status"
            className={`badge badge-sm ${
              isCustomOffset ? 'badge-primary badge-outline' : 'badge-ghost'
            }`}
          >
            {positionStatusLabel}
          </span>
        </div>
      </div>
    </div>
  );
}
