/**
 * Epic 4: Breadcrumbs — Path navigation for the mod explorer.
 * Shows clickable path segments with overflow truncation.
 */

import { observeElementRect, useVirtualizer } from '@tanstack/react-virtual';
import { Folder, Home, Search, Star } from 'lucide-react';
import {
  useEffect,
  useMemo,
  useRef,
  useState,
  type FocusEvent,
  type KeyboardEvent,
  type UIEvent,
} from 'react';
import { useTranslation } from 'react-i18next';
import { useAppStore } from '@/app/store';
import { useThumbnail } from '@/entities/mod';
import type { WorkspaceExplorerNode } from '@/entities/workspace';
import { LiquidSurface } from '@/shared/ui/liquid';

interface BreadcrumbsProps {
  path: string[];
  onNavigate: (index: number) => void;
  previousFolderItems?: WorkspaceExplorerNode[];
  hasMorePreviousFolders?: boolean;
  isLoadingMorePreviousFolders?: boolean;
  loadMorePreviousFolders?: () => Promise<unknown> | void;
  onNavigateToPreviousFolder?: (name: string) => void;
  onPreviousFolderOpenChange?: (open: boolean) => void;
  onPreviousFolderSearchChange?: (query: string) => void;
  onGoHome: () => void;
  isRootHidden?: boolean;
}

interface PreviousFolderItemProps {
  folder: WorkspaceExplorerNode;
  onNavigate: (name: string) => void;
}

interface VisiblePathSegment {
  label: string;
  realIndex: number | null;
}

const COMPACT_BREADCRUMB_WIDTH = 260;

function PreviousFolderItem({ folder, onNavigate }: PreviousFolderItemProps) {
  const activeGameId = useAppStore((state) => state.activeGameId);
  const shouldFetch = Boolean(
    folder.is_directory !== false &&
    folder.display_mode !== 'internal_assets' &&
    !folder.conflict_group_id,
  );
  const { data: thumbnailSrc } = useThumbnail(activeGameId ?? '', folder.path, shouldFetch);
  const [failedSrc, setFailedSrc] = useState<string | null>(null);

  return (
    <button
      type="button"
      onClick={() => onNavigate(folder.folder_name || folder.name)}
      className="group flex min-w-0 items-center gap-3 rounded-lg border border-transparent px-2 py-2 text-left transition-[background-color,border-color] duration-150 hover:border-base-content/8 hover:bg-base-content/6 focus-visible:border-primary/50 focus-visible:bg-primary/8 focus-visible:outline-none"
    >
      <span className="grid size-10 shrink-0 overflow-hidden rounded-lg bg-base-300/70 ring-1 ring-base-content/6">
        {thumbnailSrc && failedSrc !== thumbnailSrc ? (
          <img
            src={thumbnailSrc}
            alt=""
            decoding="async"
            className="size-full object-cover transition-opacity duration-150 group-hover:opacity-85"
            onError={() => setFailedSrc(thumbnailSrc)}
          />
        ) : (
          <Folder size={16} className="m-auto text-base-content/35" aria-hidden="true" />
        )}
      </span>
      <span className="min-w-0 flex-1 truncate text-sm font-medium text-base-content/80 group-hover:text-base-content">
        {folder.name}
      </span>
      {folder.is_favorite && (
        <Star size={14} className="shrink-0 fill-warning text-warning" aria-hidden="true" />
      )}
    </button>
  );
}

interface PreviousFolderMenuProps {
  label: string;
  searchQuery: string;
  onSearchChange: (query: string) => void;
  previousFolders: WorkspaceExplorerNode[];
  onNavigate: (name: string) => void;
  onScroll: (event: UIEvent<HTMLDivElement>) => void;
  searchInputRef: React.RefObject<HTMLInputElement | null>;
}

function PreviousFolderMenu({
  label,
  searchQuery,
  onSearchChange,
  previousFolders,
  onNavigate,
  onScroll,
  searchInputRef,
}: PreviousFolderMenuProps) {
  'use no memo';

  const { t } = useTranslation('folder_grid');
  const listRef = useRef<HTMLDivElement>(null);
  const rowCount = Math.ceil(previousFolders.length / 2);
  // eslint-disable-next-line react-hooks/incompatible-library
  const rowVirtualizer = useVirtualizer({
    count: rowCount,
    getScrollElement: () => listRef.current,
    estimateSize: () => 58,
    overscan: 4,
    initialRect: { width: 600, height: 288 },
    observeElementRect: (instance, cb) =>
      observeElementRect(instance, (rect) =>
        cb(rect.height > 0 ? rect : { width: 600, height: 288 }),
      ),
  });

  return (
    <div className="absolute left-0 top-full z-50 pt-2">
      <LiquidSurface
        liquidRole="overlay"
        className="w-[40rem] max-w-[calc(100vw-2rem)] animate-in fade-in-0 zoom-in-95 rounded-xl shadow-xl duration-150"
      >
        <div
          id="breadcrumb-previous-folder-menu"
          role="dialog"
          aria-label={t('breadcrumbs.previous_folder_menu', { folder: label })}
          className="p-3"
        >
          <label className="input input-sm flex h-10 items-center gap-2 rounded-lg border-base-content/8 bg-base-200/65 px-3 shadow-none">
            <Search size={15} className="text-base-content/45" aria-hidden="true" />
            <input
              ref={searchInputRef}
              type="search"
              value={searchQuery}
              onChange={(event) => onSearchChange(event.target.value)}
              placeholder={t('breadcrumbs.search_previous_folder')}
              aria-label={t('breadcrumbs.search_previous_folder')}
              className="grow text-sm"
            />
          </label>

          <div
            ref={listRef}
            data-testid="breadcrumb-previous-folder-list"
            className="custom-scrollbar mt-3 max-h-72 overflow-y-auto pr-1"
            onScroll={onScroll}
          >
            {rowCount > 0 && (
              <div
                className="relative w-full"
                style={{ height: `${rowVirtualizer.getTotalSize()}px` }}
              >
                {rowVirtualizer.getVirtualItems().map((virtualRow) => {
                  const startIndex = virtualRow.index * 2;
                  const rowItems = previousFolders.slice(startIndex, startIndex + 2);
                  return (
                    <div
                      key={virtualRow.key}
                      data-index={virtualRow.index}
                      ref={rowVirtualizer.measureElement}
                      className="absolute left-0 top-0 grid w-full grid-cols-2 gap-1.5 pb-1.5"
                      style={{ transform: `translateY(${virtualRow.start}px)` }}
                    >
                      {rowItems.map((folder) => (
                        <PreviousFolderItem
                          key={folder.path}
                          folder={folder}
                          onNavigate={onNavigate}
                        />
                      ))}
                    </div>
                  );
                })}
              </div>
            )}
          </div>

          {previousFolders.length === 0 && (
            <p className="px-1 py-3 text-center text-xs text-base-content/50">
              {t('breadcrumbs.no_previous_folder_results')}
            </p>
          )}
        </div>
      </LiquidSurface>
    </div>
  );
}

export default function ExplorerBreadcrumbs({
  path,
  onNavigate,
  previousFolderItems = [],
  hasMorePreviousFolders = false,
  isLoadingMorePreviousFolders = false,
  loadMorePreviousFolders,
  onNavigateToPreviousFolder,
  onPreviousFolderOpenChange,
  onPreviousFolderSearchChange,
  onGoHome,
  isRootHidden = false,
}: BreadcrumbsProps) {
  const { t } = useTranslation('folder_grid');
  const [isPreviousFolderOpen, setIsPreviousFolderOpen] = useState(false);
  const [previousFolderSearch, setPreviousFolderSearch] = useState('');
  const [isCompact, setIsCompact] = useState(false);
  const breadcrumbRef = useRef<HTMLDivElement>(null);
  const previousFolderButtonRef = useRef<HTMLButtonElement>(null);
  const searchInputRef = useRef<HTMLInputElement>(null);
  const isHoveredRef = useRef(false);
  const focusSearchOnOpenRef = useRef(false);
  const callbacksRef = useRef({ onPreviousFolderOpenChange, onPreviousFolderSearchChange });
  useEffect(() => {
    callbacksRef.current = { onPreviousFolderOpenChange, onPreviousFolderSearchChange };
  });
  const pathKey = path.join('\0');
  const prevPathKeyRef = useRef(pathKey);
  const maxVisibleSegments = isCompact ? 2 : 4;
  const MAX_VISIBLE = maxVisibleSegments;
  const shouldTruncate = path.length > MAX_VISIBLE;
  const visiblePath: VisiblePathSegment[] = shouldTruncate
    ? isCompact
      ? [
          { label: '…', realIndex: null },
          { label: path[path.length - 1], realIndex: path.length - 1 },
        ]
      : [
          { label: path[0], realIndex: 0 },
          { label: '…', realIndex: null },
          ...path.slice(-2).map((label, index) => ({
            label,
            realIndex: path.length - 2 + index,
          })),
        ]
    : path.map((label, realIndex) => ({ label, realIndex }));
  const previousPathIndex = path.length - 2;
  const previousFolders = useMemo(() => {
    if (!isPreviousFolderOpen) {
      return [];
    }
    const query = previousFolderSearch.toLocaleLowerCase();
    return [...previousFolderItems]
      .filter((folder) => folder.name.toLocaleLowerCase().includes(query))
      .sort((left, right) => {
        if (left.is_favorite !== right.is_favorite) {
          return left.is_favorite ? -1 : 1;
        }

        return left.name.localeCompare(right.name, undefined, { sensitivity: 'base' });
      });
  }, [isPreviousFolderOpen, previousFolderItems, previousFolderSearch]);

  const setPreviousFolderMenuOpen = (open: boolean, focusSearch = false) => {
    focusSearchOnOpenRef.current = open && focusSearch;
    setIsPreviousFolderOpen(open);
    callbacksRef.current.onPreviousFolderOpenChange?.(open);
    if (!open) {
      setPreviousFolderSearch('');
      callbacksRef.current.onPreviousFolderSearchChange?.('');
    }
  };

  const closePreviousFolder = () => setPreviousFolderMenuOpen(false);

  useEffect(() => {
    if (prevPathKeyRef.current === pathKey) {
      return;
    }
    prevPathKeyRef.current = pathKey;
    focusSearchOnOpenRef.current = false;
    setIsPreviousFolderOpen(false);
    setPreviousFolderSearch('');
    callbacksRef.current.onPreviousFolderOpenChange?.(false);
    callbacksRef.current.onPreviousFolderSearchChange?.('');
  }, [pathKey]);

  useEffect(() => {
    if (!isPreviousFolderOpen || !focusSearchOnOpenRef.current) {
      return;
    }
    focusSearchOnOpenRef.current = false;
    searchInputRef.current?.focus();
  }, [isPreviousFolderOpen]);

  useEffect(() => {
    const element = breadcrumbRef.current;
    if (!element || !('ResizeObserver' in window)) return;

    const observer = new ResizeObserver(([entry]) => {
      if (!entry) return;
      setIsCompact(entry.contentRect.width < COMPACT_BREADCRUMB_WIDTH);
    });

    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  const handlePreviousFolderBlur = (event: FocusEvent<HTMLDivElement>) => {
    if (!event.currentTarget.contains(event.relatedTarget)) {
      closePreviousFolder();
    }
  };
  const handlePreviousFolderKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key !== 'Escape') return;

    event.preventDefault();
    closePreviousFolder();
    previousFolderButtonRef.current?.focus();
  };
  const handlePreviousFolderScroll = (event: UIEvent<HTMLDivElement>) => {
    if (!hasMorePreviousFolders || isLoadingMorePreviousFolders || !loadMorePreviousFolders) {
      return;
    }
    const list = event.currentTarget;
    if (list.scrollHeight - list.scrollTop - list.clientHeight <= 64) {
      void loadMorePreviousFolders();
    }
  };

  return (
    <div
      ref={breadcrumbRef}
      className="breadcrumbs text-sm text-base-content/50 font-medium min-w-0 overflow-visible"
    >
      <ul className="flex-nowrap">
        {!isRootHidden && (
          <li>
            <button
              onClick={onGoHome}
              className="hover:text-primary transition-colors flex items-center gap-1"
            >
              <Home size={14} />
              <span className="hidden sm:inline text-xs">{t('breadcrumbs.root')}</span>
            </button>
          </li>
        )}
        {visiblePath.map(({ label, realIndex }, index) => {
          const isPlaceholder = realIndex === null;
          const isPreviousFolder = realIndex === previousPathIndex && onNavigateToPreviousFolder;

          return (
            <li key={`${label}-${index}`}>
              {isPlaceholder ? (
                <span
                  className="text-base-content/30 text-xs"
                  title={path.slice(0, -1).join(' / ')}
                >
                  …
                </span>
              ) : isPreviousFolder ? (
                <div
                  className="relative"
                  onMouseEnter={() => {
                    isHoveredRef.current = true;
                    setPreviousFolderMenuOpen(true, false);
                  }}
                  onMouseLeave={() => {
                    isHoveredRef.current = false;
                    closePreviousFolder();
                  }}
                  onFocus={() => {
                    if (!isPreviousFolderOpen && !isHoveredRef.current) {
                      setPreviousFolderMenuOpen(true, true);
                    }
                  }}
                  onBlur={handlePreviousFolderBlur}
                  onKeyDown={handlePreviousFolderKeyDown}
                >
                  <button
                    ref={previousFolderButtonRef}
                    type="button"
                    onClick={() => onNavigate(realIndex)}
                    aria-expanded={isPreviousFolderOpen}
                    aria-controls="breadcrumb-previous-folder-menu"
                    className="hover:text-primary transition-colors hover:underline truncate max-w-30 text-xs"
                    title={label}
                  >
                    {label}
                  </button>

                  {isPreviousFolderOpen && (
                    <PreviousFolderMenu
                      label={label}
                      searchQuery={previousFolderSearch}
                      onSearchChange={(nextValue) => {
                        setPreviousFolderSearch(nextValue);
                        callbacksRef.current.onPreviousFolderSearchChange?.(nextValue);
                      }}
                      previousFolders={previousFolders}
                      onNavigate={onNavigateToPreviousFolder}
                      onScroll={handlePreviousFolderScroll}
                      searchInputRef={searchInputRef}
                    />
                  )}
                </div>
              ) : (
                <button
                  onClick={() => onNavigate(realIndex)}
                  className="hover:text-primary transition-colors hover:underline truncate max-w-30 text-xs"
                  title={label}
                >
                  {label}
                </button>
              )}
            </li>
          );
        })}
      </ul>
    </div>
  );
}
