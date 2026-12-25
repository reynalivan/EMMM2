import { useEffect, useId, useLayoutEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { Layers } from 'lucide-react';
import {
  formatControlSectionLabel,
  type BindingShareSummary,
} from '@/shared/lib/keybindingDisplay';

const MAX_VISIBLE_MEMBERS = 6;
const TOOLTIP_MARGIN = 8;
const TOOLTIP_WIDTH = 256;

export interface SharedKeyLabels {
  ariaShared: (count: number) => string;
  ariaSameTarget: (count: number) => string;
  hintActive: string;
  hintSameTarget: string;
  moreCount: (count: number) => string;
  clickHint?: string;
}

interface SharedKeyIndicatorProps {
  summary: BindingShareSummary;
  labels: SharedKeyLabels;
  /** When true (e.g. inside the Shared filter tab), shows a compact count next to the icon. */
  showCount?: boolean;
  /** Optional click handler (e.g. inline rebind in KeysheetModal). */
  onClick?: () => void;
}

interface TooltipCoords {
  top: number;
  left: number;
  placement: 'top' | 'bottom';
}

export function SharedKeyIndicator({
  summary,
  labels,
  showCount = false,
  onClick,
}: SharedKeyIndicatorProps) {
  const triggerRef = useRef<HTMLButtonElement | null>(null);
  const tooltipId = useId();
  const [open, setOpen] = useState(false);
  const [coords, setCoords] = useState<TooltipCoords | null>(null);

  const count = summary.isSameScope ? summary.sameScopeMods : summary.totalMods;
  const label = summary.isSameScope
    ? labels.ariaSameTarget(summary.sameScopeMods)
    : labels.ariaShared(summary.totalMods);
  const hint = summary.isSameScope ? labels.hintSameTarget : labels.hintActive;
  const visibleMembers = summary.otherMembers.slice(0, MAX_VISIBLE_MEMBERS);
  const remainingCount = Math.max(0, summary.otherMembers.length - visibleMembers.length);

  useLayoutEffect(() => {
    if (!open || !triggerRef.current) return;
    const rect = triggerRef.current.getBoundingClientRect();
    const spaceAbove = rect.top;
    const placement: 'top' | 'bottom' = spaceAbove > 180 ? 'top' : 'bottom';
    const preferredLeft = rect.left + rect.width / 2 - TOOLTIP_WIDTH / 2;
    const maxLeft = Math.max(TOOLTIP_MARGIN, window.innerWidth - TOOLTIP_WIDTH - TOOLTIP_MARGIN);
    const left = Math.min(Math.max(TOOLTIP_MARGIN, preferredLeft), maxLeft);
    const top = placement === 'top' ? rect.top - 6 : rect.bottom + 6;
    setCoords({ top, left, placement });
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const close = () => setOpen(false);
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') close();
    };
    window.addEventListener('scroll', close, true);
    window.addEventListener('resize', close);
    window.addEventListener('keydown', onKeyDown);
    return () => {
      window.removeEventListener('scroll', close, true);
      window.removeEventListener('resize', close);
      window.removeEventListener('keydown', onKeyDown);
    };
  }, [open]);

  const toneClass = summary.isSameScope
    ? 'text-base-content/70 hover:bg-base-300/80 hover:text-base-content'
    : 'text-base-content/35 hover:bg-base-300/60 hover:text-base-content/80';

  return (
    <>
      <button
        ref={triggerRef}
        type="button"
        className={`inline-flex h-5 shrink-0 items-center justify-center gap-0.5 rounded px-1 transition-colors focus-visible:outline focus-visible:outline-2 focus-visible:outline-primary ${
          onClick ? 'cursor-pointer' : 'cursor-default'
        } ${showCount ? 'bg-base-content/8' : ''} ${toneClass}`}
        aria-label={label}
        aria-describedby={open ? tooltipId : undefined}
        onMouseEnter={() => setOpen(true)}
        onMouseLeave={() => setOpen(false)}
        onFocus={() => setOpen(true)}
        onBlur={() => setOpen(false)}
        onClick={onClick}
      >
        <Layers size={11} aria-hidden="true" />
        {showCount && (
          <span className="text-[10px] leading-none font-medium tabular-nums">×{count}</span>
        )}
      </button>
      {open &&
        coords &&
        createPortal(
          <div
            id={tooltipId}
            role="tooltip"
            style={{
              position: 'fixed',
              top: coords.top,
              left: coords.left,
              width: TOOLTIP_WIDTH,
              transform: coords.placement === 'top' ? 'translateY(-100%)' : undefined,
            }}
            className="pointer-events-none z-[9999] rounded-lg border border-base-content/15 bg-base-200 px-3 py-2 text-left text-[11px] text-base-content shadow-lg"
          >
            <div className="flex items-center gap-1.5 font-medium">
              <Layers size={11} aria-hidden="true" className="shrink-0 text-base-content/65" />
              <span className="truncate">{label}</span>
            </div>
            <p className="mt-0.5 text-[10px] leading-snug text-base-content/60">{hint}</p>
            {visibleMembers.length > 0 && (
              <ul className="mt-2 space-y-1 border-t border-base-content/10 pt-1.5">
                {visibleMembers.map((member) => (
                  <li
                    key={`${member.folderPath}:${member.sectionName}`}
                    className="flex min-w-0 items-baseline justify-between gap-2 text-[10px]"
                  >
                    <span className="min-w-0 truncate text-base-content/85">{member.modName}</span>
                    <span className="shrink-0 truncate font-mono text-base-content/45">
                      {formatControlSectionLabel(member.sectionName)}
                    </span>
                  </li>
                ))}
                {remainingCount > 0 && (
                  <li className="text-[10px] text-base-content/50">
                    {labels.moreCount(remainingCount)}
                  </li>
                )}
              </ul>
            )}
            {onClick && labels.clickHint && (
              <p className="mt-1.5 border-t border-base-content/10 pt-1 text-[10px] text-base-content/55">
                {labels.clickHint}
              </p>
            )}
          </div>,
          document.body,
        )}
    </>
  );
}
