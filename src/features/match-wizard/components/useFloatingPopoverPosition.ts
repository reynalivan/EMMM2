import { useCallback, useLayoutEffect, useRef, useState } from 'react';

export type FloatingPopoverPosition = {
  left: number;
  top?: number;
  bottom?: number;
  width: number;
  maxHeight: number;
  openAbove: boolean;
};

type Options = {
  open: boolean;
  minWidth?: number;
  maxWidth?: number;
  maxHeight?: number;
  minHeight?: number;
  flipThreshold?: number;
  margin?: number;
  gap?: number;
};

export function useFloatingPopoverPosition<Trigger extends HTMLElement>({
  open,
  minWidth = 320,
  maxWidth = 384,
  maxHeight: maxPopoverHeight = 360,
  flipThreshold = 280,
  margin = 8,
  gap = 6,
}: Options) {
  const triggerRef = useRef<Trigger>(null);
  const popoverRef = useRef<HTMLDivElement>(null);
  const [popoverPosition, setPopoverPosition] = useState<FloatingPopoverPosition | null>(null);
  const [portalContainer, setPortalContainer] = useState<HTMLElement | null>(null);

  const updatePopoverPosition = useCallback(() => {
    const trigger = triggerRef.current;
    if (!trigger) return;
    setPortalContainer(trigger.closest('dialog') ?? document.body);
    const rect = trigger.getBoundingClientRect();
    const width = Math.min(
      Math.max(rect.width, minWidth),
      Math.min(maxWidth, window.innerWidth - margin * 2),
    );
    const left = Math.min(Math.max(margin, rect.left), window.innerWidth - width - margin);
    const below = window.innerHeight - rect.bottom - margin - gap;
    const above = rect.top - margin - gap;
    const openAbove = below < flipThreshold && above > below;
    const availableHeight = openAbove ? above : below;
    const maxHeight = Math.max(0, Math.min(maxPopoverHeight, availableHeight));
    const position: FloatingPopoverPosition = openAbove
      ? {
          left,
          bottom: window.innerHeight - rect.top + gap,
          width,
          maxHeight,
          openAbove: true,
        }
      : {
          left,
          top: rect.bottom + gap,
          width,
          maxHeight,
          openAbove: false,
        };
    setPopoverPosition(position);
  }, [flipThreshold, gap, margin, maxPopoverHeight, maxWidth, minWidth]);

  useLayoutEffect(() => {
    if (!open) return;
    const handleScroll = (event: Event) => {
      if (popoverRef.current?.contains(event.target as Node)) return;
      updatePopoverPosition();
    };
    updatePopoverPosition();
    window.addEventListener('resize', updatePopoverPosition);
    window.addEventListener('scroll', handleScroll, true);
    return () => {
      window.removeEventListener('resize', updatePopoverPosition);
      window.removeEventListener('scroll', handleScroll, true);
    };
  }, [open, updatePopoverPosition]);

  return { triggerRef, popoverRef, popoverPosition, portalContainer };
}
