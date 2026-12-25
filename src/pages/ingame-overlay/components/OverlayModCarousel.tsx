import { CheckCircle2, ChevronLeft, ChevronRight, Circle } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { WorkspaceExplorerNode } from '@/shared/api/tauri/bindings';

interface OverlayModCarouselProps {
  mods: WorkspaceExplorerNode[];
  focusIdx: number;
  busyPath: string | null;
  onFocusChange: (nextIdx: number) => void;
  onToggleMod: (mod: WorkspaceExplorerNode) => void;
}

export function OverlayModCarousel({
  mods,
  focusIdx,
  busyPath,
  onFocusChange,
  onToggleMod,
}: OverlayModCarouselProps) {
  const { t } = useTranslation(['settings', 'common']);

  if (mods.length === 0) {
    return (
      <div className="flex flex-1 items-center justify-center">
        <p className="text-xs text-base-content/50">
          {t('common:labels.no_results', 'No matching mods')}
        </p>
      </div>
    );
  }

  const safeIdx = Math.min(Math.max(focusIdx, 0), mods.length - 1);
  const current = mods[safeIdx];
  const prev = safeIdx > 0 ? mods[safeIdx - 1] : null;
  const next = safeIdx < mods.length - 1 ? mods[safeIdx + 1] : null;

  return (
    <div className="flex flex-1 flex-col items-center justify-center gap-4 px-2 py-4">
      <div className="flex w-full items-center justify-center gap-3">
        <button
          type="button"
          disabled={!prev}
          aria-label={t('common:actions.previous', 'Previous')}
          onClick={() => onFocusChange(Math.max(safeIdx - 1, 0))}
          className="btn btn-circle btn-ghost btn-sm shrink-0 disabled:opacity-25"
        >
          <ChevronLeft size={18} />
        </button>

        <div className="grid w-full max-w-2xl grid-cols-[1fr_1.6fr_1fr] items-center gap-3">
          {prev ? (
            <button
              type="button"
              onClick={() => onFocusChange(safeIdx - 1)}
              className="flex h-36 flex-col items-center justify-center gap-2 rounded-xl border border-base-content/10 bg-base-200/40 p-3 text-center opacity-55 transition-opacity hover:opacity-85"
            >
              <span className="line-clamp-2 text-[11px] font-medium">{prev.display_name}</span>
              {prev.is_enabled ? (
                <CheckCircle2 size={14} className="text-success" />
              ) : (
                <Circle size={14} className="text-base-content/35" />
              )}
            </button>
          ) : (
            <div className="h-36 rounded-xl border border-dashed border-base-content/10 opacity-30" />
          )}

          <button
            type="button"
            disabled={busyPath === current.path || !current.capabilities.can_toggle}
            onClick={() => onToggleMod(current)}
            className="flex h-48 flex-col items-center justify-between rounded-2xl border-2 border-primary/60 bg-base-200/80 p-4 text-center shadow-sm transition-colors hover:bg-base-200 disabled:opacity-60"
          >
            <div className="flex w-full items-center justify-between text-[10px] font-mono text-base-content/55 tabular-nums">
              <span>
                {safeIdx + 1} / {mods.length}
              </span>
              <span
                className={`badge badge-xs gap-1 ${
                  current.is_enabled ? 'badge-success' : 'badge-ghost'
                }`}
              >
                {current.is_enabled ? <CheckCircle2 size={10} /> : <Circle size={10} />}
                {current.is_enabled
                  ? t('settings:overlay_gamepad.hints.enabled', 'Enabled')
                  : t('settings:overlay_gamepad.hints.disabled', 'Disabled')}
              </span>
            </div>

            <div className="px-2">
              <p className="line-clamp-3 text-sm font-semibold">{current.display_name}</p>
            </div>

            <span className="text-[11px] font-medium text-primary">
              {current.is_enabled
                ? t('settings:overlay_gamepad.hints.click_disable', 'Click or press A to disable')
                : t('settings:overlay_gamepad.hints.click_enable', 'Click or press A to enable')}
            </span>
          </button>

          {next ? (
            <button
              type="button"
              onClick={() => onFocusChange(safeIdx + 1)}
              className="flex h-36 flex-col items-center justify-center gap-2 rounded-xl border border-base-content/10 bg-base-200/40 p-3 text-center opacity-55 transition-opacity hover:opacity-85"
            >
              <span className="line-clamp-2 text-[11px] font-medium">{next.display_name}</span>
              {next.is_enabled ? (
                <CheckCircle2 size={14} className="text-success" />
              ) : (
                <Circle size={14} className="text-base-content/35" />
              )}
            </button>
          ) : (
            <div className="h-36 rounded-xl border border-dashed border-base-content/10 opacity-30" />
          )}
        </div>

        <button
          type="button"
          disabled={!next}
          aria-label={t('common:actions.next', 'Next')}
          onClick={() => onFocusChange(Math.min(safeIdx + 1, mods.length - 1))}
          className="btn btn-circle btn-ghost btn-sm shrink-0 disabled:opacity-25"
        >
          <ChevronRight size={18} />
        </button>
      </div>
    </div>
  );
}
