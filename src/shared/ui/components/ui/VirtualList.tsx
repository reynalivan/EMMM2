'use no memo';

import { useCallback, useMemo, useState, type ReactNode } from 'react';
import { useVirtualizer } from '@tanstack/react-virtual';
import { cn } from '@/shared/lib/utils';

interface VirtualListProps<T> {
  items: readonly T[];
  getItemKey: (item: T) => string;
  estimateSize: (item: T) => number;
  renderItem: (item: T) => ReactNode;
  stickyItemContent?: (item: T, index: number) => ReactNode;
  stickyItemOffset?: number;
  ariaLabel: string;
  className?: string;
  contentClassName?: string;
  overscan?: number;
  initialOffset?: number | (() => number);
  onScrollOffsetChange?: (offset: number) => void;
}

export default function VirtualList<T>({
  items,
  getItemKey,
  estimateSize,
  renderItem,
  stickyItemContent,
  stickyItemOffset = 0,
  ariaLabel,
  className,
  contentClassName,
  overscan = 6,
  initialOffset,
  onScrollOffsetChange,
}: VirtualListProps<T>) {
  const [scrollElement, setScrollElement] = useState<HTMLDivElement | null>(null);
  const [scrollOffset, setScrollOffset] = useState(0);
  const [resolvedInitialOffset] = useState(() =>
    typeof initialOffset === 'function' ? initialOffset() : (initialOffset ?? 0),
  );
  const setScrollRef = useCallback((element: HTMLDivElement | null) => {
    setScrollElement(element);
  }, []);
  const itemKeys = useMemo(() => items.map(getItemKey), [items, getItemKey]);
  const getVirtualItemKey = useCallback((index: number) => itemKeys[index]!, [itemKeys]);

  // eslint-disable-next-line react-hooks/incompatible-library
  const virtualizer = useVirtualizer({
    count: items.length,
    getScrollElement: () => scrollElement,
    estimateSize: (index) => estimateSize(items[index]!),
    getItemKey: getVirtualItemKey,
    overscan,
    initialOffset: resolvedInitialOffset,
    initialRect: { width: 0, height: 1_000 },
  });
  const firstVisibleItem = virtualizer.getVirtualItems().find((item) => item.end > scrollOffset);
  const stickyItem =
    (scrollOffset > 0 || stickyItemOffset > 0) && firstVisibleItem && stickyItemContent
      ? stickyItemContent(items[firstVisibleItem.index]!, firstVisibleItem.index)
      : null;

  return (
    <div
      ref={setScrollRef}
      className={cn('relative min-h-0 flex-1 overflow-y-auto overscroll-contain', className)}
      role="list"
      aria-label={ariaLabel}
      onScroll={(event) => {
        const nextOffset = event.currentTarget.scrollTop;
        if (stickyItemContent) setScrollOffset(nextOffset);
        onScrollOffsetChange?.(nextOffset);
      }}
    >
      {stickyItem && (
        <div className="pointer-events-none sticky z-30 h-0" style={{ top: stickyItemOffset }}>
          <div className="pointer-events-auto absolute inset-x-0 top-0 pr-3">{stickyItem}</div>
        </div>
      )}
      <div
        className={cn('relative w-full', contentClassName)}
        style={{ height: `${virtualizer.getTotalSize()}px` }}
      >
        {virtualizer.getVirtualItems().map((virtualItem) => {
          const item = items[virtualItem.index];
          if (!item) return null;

          return (
            <div
              key={virtualItem.key}
              ref={virtualizer.measureElement}
              data-index={virtualItem.index}
              role="listitem"
              className="absolute left-0 top-0 w-full"
              style={{ transform: `translateY(${virtualItem.start}px)` }}
            >
              {renderItem(item)}
            </div>
          );
        })}
      </div>
    </div>
  );
}
