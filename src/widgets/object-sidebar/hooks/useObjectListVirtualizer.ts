'use no memo';

/**
 * useObjectListVirtualizer — virtualizer, sticky header, and Object Mode
 * data-shaping logic extracted from useObjectListLogic to keep it cohesive.
 */

import { useState, useMemo, useCallback, useEffect, useRef } from 'react';
import { useVirtualizer } from '@tanstack/react-virtual';
import type { GameSchema, CategoryDef } from '@/entities/game-object';
import type { WorkspaceObjectNode } from '@/entities/workspace';

/** Discriminated union for flat list items in Object Mode */
export type FlatItem =
  | { type: 'header'; category: CategoryDef; count: number }
  | { type: 'sub-header'; label: string; parentCategory: string; count: number }
  | { type: 'row'; obj: WorkspaceObjectNode };

interface VirtualizerOptions {
  objects: WorkspaceObjectNode[];
  schema: GameSchema | undefined;
  selectedObjectFolderPath: string | null;
  isMobile: boolean;
  sortBy?: 'name' | 'date' | 'rarity';
}

function sortedRows(
  rows: WorkspaceObjectNode[],
  sortBy: 'name' | 'date' | 'rarity',
): WorkspaceObjectNode[] {
  return rows.slice().sort((left, right) => {
    if (left.is_pinned !== right.is_pinned) {
      return left.is_pinned ? -1 : 1;
    }
    if (sortBy === 'name') {
      return left.name.localeCompare(right.name, undefined, { sensitivity: 'base' });
    }
    return 0;
  });
}

export function useObjectListVirtualizer({
  objects,
  schema,
  selectedObjectFolderPath,
  isMobile,
  sortBy = 'name',
}: VirtualizerOptions) {
  const [scrollElement, setScrollElement] = useState<HTMLDivElement | null>(null);
  const parentRef = useCallback((element: HTMLDivElement | null) => {
    setScrollElement(element);
  }, []);

  // Group objects by category
  const groupedObjects = useMemo(() => {
    const groups: Record<string, WorkspaceObjectNode[]> = {};
    for (const obj of objects) {
      const key = obj.object_type || 'Other';
      if (!groups[key]) groups[key] = [];
      groups[key].push(obj);
    }
    return groups;
  }, [objects]);

  // Flatten: no collapse — always show all items. Skip empty categories.
  const flatObjectItems = useMemo((): FlatItem[] => {
    const categories = schema?.categories ?? [
      { name: 'Character', icon: 'User', color: 'primary' },
      { name: 'Weapon', icon: 'Sword', color: 'secondary' },
      { name: 'UI', icon: 'Layout', color: 'accent' },
      { name: 'Other', icon: 'Package', color: 'neutral' },
    ];

    const items: FlatItem[] = [];
    const matchedTypes = new Set<string>();

    for (const cat of categories) {
      const catObjects = groupedObjects[cat.name] ?? [];
      const count = catObjects.length;
      matchedTypes.add(cat.name);

      // Skip empty categories entirely
      if (count === 0) continue;

      items.push({ type: 'header', category: cat, count });

      // "Other" category: sub-group by sub_category
      if (cat.name === 'Other' && catObjects.length > 0) {
        const subGroups: Record<string, WorkspaceObjectNode[]> = {};
        const noSubCat: WorkspaceObjectNode[] = [];
        for (const obj of catObjects) {
          if (obj.sub_category) {
            if (!subGroups[obj.sub_category]) subGroups[obj.sub_category] = [];
            subGroups[obj.sub_category].push(obj);
          } else {
            noSubCat.push(obj);
          }
        }

        for (const subCat of Object.keys(subGroups).sort()) {
          const subObjects = sortedRows(subGroups[subCat], sortBy);
          items.push({
            type: 'sub-header',
            label: subCat,
            parentCategory: cat.name,
            count: subObjects.length,
          });
          for (const obj of subObjects) {
            items.push({ type: 'row', obj });
          }
        }

        const sortedNoSubCat = sortedRows(noSubCat, sortBy);
        for (const obj of sortedNoSubCat) {
          items.push({ type: 'row', obj });
        }
      } else {
        const sortedCatObjects = sortedRows(catObjects, sortBy);
        for (const obj of sortedCatObjects) {
          items.push({ type: 'row', obj });
        }
      }
    }

    // Collect objects whose type doesn't match any schema category
    const uncategorized: WorkspaceObjectNode[] = [];
    for (const [type, objs] of Object.entries(groupedObjects)) {
      if (!matchedTypes.has(type)) {
        uncategorized.push(...objs);
      }
    }

    if (uncategorized.length > 0) {
      items.push({
        type: 'header',
        category: { name: 'Uncategorized', icon: 'HelpCircle', color: 'warning' },
        count: uncategorized.length,
      });
      const sortedUncategorized = sortedRows(uncategorized, sortBy);
      for (const obj of sortedUncategorized) {
        items.push({ type: 'row', obj });
      }
    }

    return items;
  }, [groupedObjects, schema, sortBy]);

  // Virtualizer — updated row heights for polish
  const totalItems = flatObjectItems.length;
  const rowHeight = isMobile ? 92 : 62;

  // eslint-disable-next-line react-hooks/incompatible-library
  const rowVirtualizer = useVirtualizer({
    count: totalItems,
    getScrollElement: () => scrollElement,
    estimateSize: (index) => {
      const item = flatObjectItems[index];
      if (item?.type === 'header') return 28;
      if (item?.type === 'sub-header') return 24;
      return rowHeight;
    },
    overscan: 10,
  });

  // Find selected item's index
  const selectedIndex = useMemo(() => {
    if (!selectedObjectFolderPath) return -1;
    return flatObjectItems.findIndex(
      (item) => item.type === 'row' && item.obj.folder_path === selectedObjectFolderPath,
    );
  }, [selectedObjectFolderPath, flatObjectItems]);

  // Sticky header logic — only update React state when the 3-state position actually changes
  const [stickyPosition, setStickyPosition] = useState<'top' | 'bottom' | null>(null);
  const viewportAnimationFrame = useRef<number | null>(null);

  useEffect(() => {
    if (!scrollElement) return;

    const updateStickyPosition = () => {
      if (selectedIndex < 0) {
        setStickyPosition((prev) => (prev === null ? prev : null));
        return;
      }

      const itemMeasure = rowVirtualizer.measurementsCache[selectedIndex];
      if (!itemMeasure) {
        setStickyPosition((prev) => (prev === null ? prev : null));
        return;
      }

      const viewTop = scrollElement.scrollTop;
      const viewBottom = viewTop + scrollElement.clientHeight;
      let next: 'top' | 'bottom' | null = null;
      if (itemMeasure.end <= viewTop) next = 'top';
      else if (itemMeasure.start >= viewBottom) next = 'bottom';

      setStickyPosition((prev) => (prev === next ? prev : next));
    };

    const scheduleViewportUpdate = () => {
      if (viewportAnimationFrame.current !== null) {
        return;
      }

      viewportAnimationFrame.current = requestAnimationFrame(() => {
        viewportAnimationFrame.current = null;
        updateStickyPosition();
      });
    };
    updateStickyPosition();

    scrollElement.addEventListener('scroll', scheduleViewportUpdate, { passive: true });
    const ro = new ResizeObserver(scheduleViewportUpdate);
    ro.observe(scrollElement);

    return () => {
      scrollElement.removeEventListener('scroll', scheduleViewportUpdate);
      ro.disconnect();
      if (viewportAnimationFrame.current !== null) {
        cancelAnimationFrame(viewportAnimationFrame.current);
        viewportAnimationFrame.current = null;
      }
    };
  }, [scrollElement, selectedIndex, rowVirtualizer.measurementsCache]);

  const scrollToSelected = useCallback(() => {
    if (selectedIndex < 0) return;
    rowVirtualizer.scrollToIndex(selectedIndex, { align: 'center', behavior: 'smooth' });
  }, [selectedIndex, rowVirtualizer]);

  return {
    parentRef,
    rowVirtualizer,
    flatObjectItems,
    totalItems,
    stickyPosition,
    selectedIndex,
    scrollToSelected,
  };
}
