/**
 * useFolderGridLayout — Virtualization, layout math, and scroll persistence.
 *
 * Extracted from useFolderGrid to keep the orchestrator cohesive.
 */

'use no memo';

import { useState, useEffect, useLayoutEffect, useCallback } from 'react';
import { useVirtualizer } from '@tanstack/react-virtual';

// Grid layout constants
const CARD_MIN_W = 180;
const CARD_INFO_H = 92;
const COMPACT_CARD_MIN_W = 200;
const COMPACT_CARD_HEIGHT = 112;
const CARDS_3D_MIN_W = 240;
const CARDS_3D_INFO_H = CARD_INFO_H;
const LIST_ROW_HEIGHT = 52;
const GAP = 12;

interface FolderGridLayoutOptions {
  parentRef: React.RefObject<HTMLDivElement | null>;
  explorerSubPath: string | undefined;
  explorerScrollOffset: number;
  setExplorerScrollOffset: (v: number) => void;
  isGridView: boolean;
  isCompactView?: boolean;
  isCards3dView?: boolean;
  itemCount: number;
}

export function calculateFolderGridLayout(
  containerWidth: number,
  isGridView: boolean,
  itemCount: number,
  isCompactView = false,
  isCards3dView = false,
) {
  const width = Math.max(0, Math.floor(containerWidth));
  const minWidth = isCards3dView ? CARDS_3D_MIN_W : isCompactView ? COMPACT_CARD_MIN_W : CARD_MIN_W;
  const columnCount = isGridView ? Math.max(1, Math.floor((width + GAP) / (minWidth + GAP))) : 1;
  const cardWidth = isGridView ? Math.floor((width - GAP * (columnCount - 1)) / columnCount) : 0;
  const cardHeight = isGridView
    ? isCards3dView
      ? Math.round(cardWidth * 1.25) + CARDS_3D_INFO_H
      : isCompactView
        ? COMPACT_CARD_HEIGHT
        : Math.round(cardWidth * 1.25) + CARD_INFO_H
    : 0;
  return {
    columnCount,
    cardWidth,
    cardHeight,
    rowCount: isGridView ? Math.ceil(itemCount / columnCount) : itemCount,
  };
}

export function useFolderGridLayout({
  parentRef,
  explorerSubPath,
  explorerScrollOffset,
  setExplorerScrollOffset,
  isGridView,
  isCompactView = false,
  isCards3dView = false,
  itemCount,
}: FolderGridLayoutOptions) {
  const [containerWidth, setContainerWidth] = useState(0);

  // ── Grid dimension math ───────────────────────────────────────────────────
  const { columnCount, cardWidth, cardHeight, rowCount } = calculateFolderGridLayout(
    containerWidth,
    isGridView,
    itemCount,
    isCompactView,
    isCards3dView,
  );

  // ── ResizeObserver ────────────────────────────────────────────────────────
  useLayoutEffect(() => {
    const el = parentRef.current;
    if (!el) return;
    setContainerWidth(el.clientWidth);
    const observer = new ResizeObserver((entries) => {
      for (const entry of entries) {
        setContainerWidth(entry.contentRect.width);
      }
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, [parentRef]);

  // ── Virtualizer ───────────────────────────────────────────────────────────
  /**
   * TanStack Virtual's useVirtualizer is technically incompatible with React Compiler
   * because it returns an object with methods that break auto-memoization.
   * We isolate it here and return a stable, pure API to the orchestrator.
   */
  const [initialScrollOffset] = useState(() => explorerScrollOffset);
  // eslint-disable-next-line react-hooks/incompatible-library
  const rowVirtualizer = useVirtualizer({
    count: rowCount,
    getScrollElement: () => parentRef.current,
    estimateSize: () => (isGridView ? cardHeight + GAP : LIST_ROW_HEIGHT),
    overscan: 5,
    initialOffset: initialScrollOffset,
  });

  // Force virtualizer to recalculate when row height changes to prevent tearing/overlaps
  useLayoutEffect(() => {
    const frame = requestAnimationFrame(() => rowVirtualizer.measure());
    return () => cancelAnimationFrame(frame);
  }, [cardHeight, isCards3dView, isCompactView, isGridView, rowVirtualizer]);

  const scrollToIndex = useCallback(
    (index: number, options?: { align?: 'start' | 'center' | 'end' | 'auto' }) => {
      rowVirtualizer.scrollToIndex(index, options);
    },
    [rowVirtualizer],
  );

  const scrollToOffset = useCallback(
    (offset: number, options?: { align?: 'start' | 'center' | 'end' | 'auto' }) => {
      rowVirtualizer.scrollToOffset(offset, options);
    },
    [rowVirtualizer],
  );

  // Reset scroll on sub-path change
  useEffect(() => {
    scrollToOffset(0);
  }, [explorerSubPath, scrollToOffset]);

  // Persist scroll offset (debounced during scroll, flushed on unmount)
  useEffect(() => {
    const el = parentRef.current;
    if (!el) return;
    let timerId: ReturnType<typeof setTimeout> | undefined;
    let pendingOffset = el.scrollTop;
    const handleScroll = () => {
      pendingOffset = el.scrollTop;
      if (timerId !== undefined) {
        clearTimeout(timerId);
      }
      timerId = setTimeout(() => {
        timerId = undefined;
        setExplorerScrollOffset(pendingOffset);
      }, 150);
    };
    el.addEventListener('scroll', handleScroll, { passive: true });
    return () => {
      el.removeEventListener('scroll', handleScroll);
      if (timerId !== undefined) {
        clearTimeout(timerId);
        setExplorerScrollOffset(pendingOffset);
      }
    };
  }, [parentRef, setExplorerScrollOffset]);

  return {
    virtualItems: rowVirtualizer.getVirtualItems(),
    totalSize: rowVirtualizer.getTotalSize(),
    scrollToIndex,
    scrollToOffset,
    columnCount,
    cardWidth,
  };
}
