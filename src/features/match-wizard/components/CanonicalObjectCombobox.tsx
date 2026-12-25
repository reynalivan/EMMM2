import { useEffect, useId, useMemo, useState } from 'react';
import { createPortal } from 'react-dom';
import { ImageIcon } from 'lucide-react';
import type {
  CanonicalClassificationCatalogEntry,
  CanonicalSuggestion,
} from '../../../shared/api/tauri/bindings.gen';
import { LiquidSurface } from '@/shared/ui/liquid';
import { ModThumbnail } from '@/entities/mod';
import { metadataChips } from './objectClassificationModel';
import { useFloatingPopoverPosition } from './useFloatingPopoverPosition';

type CanonicalObjectComboboxProps = {
  ariaLabel?: string;
  categoryLabel?: (category: string) => string;
  disabled?: boolean;
  emptyLabel: string;
  entries: CanonicalClassificationCatalogEntry[];
  entriesByKey?: ReadonlyMap<string, CanonicalClassificationCatalogEntry>;
  manualOptionHint?: string;
  manualOptionLabel?: string;
  onSelectManual?: () => void;
  searchPlaceholder?: string;
  suggestions: CanonicalSuggestion[];
  selectedEntryKey: string | null;
  onSelect: (entryKey: string) => void;
};

const MAX_VISIBLE_RESULTS = 24;

function searchRank(
  normalizedQuery: string,
  entry: CanonicalClassificationCatalogEntry,
): number | null {
  if (!normalizedQuery) return 0;
  const name = entry.name.toLocaleLowerCase();
  if (name === normalizedQuery) return 0;
  if (name.startsWith(normalizedQuery)) return 1;
  if (name.includes(normalizedQuery)) return 2;
  if (entry.aliases.some((alias) => alias.toLocaleLowerCase() === normalizedQuery)) return 3;
  if (entry.aliases.some((alias) => alias.toLocaleLowerCase().includes(normalizedQuery))) return 4;
  return null;
}

function entryMetadataLabels(entry: CanonicalClassificationCatalogEntry): string[] {
  return metadataChips(entry, null)
    .slice(0, 2)
    .map((chip) => `${chip.label}: ${chip.value}`);
}

export function CanonicalObjectCombobox({
  ariaLabel = 'Canonical object',
  categoryLabel = (category) => category,
  disabled = false,
  emptyLabel,
  entries,
  entriesByKey: providedEntriesByKey,
  manualOptionHint,
  manualOptionLabel,
  onSelectManual,
  searchPlaceholder = 'Search canonical object',
  suggestions,
  selectedEntryKey,
  onSelect,
}: CanonicalObjectComboboxProps) {
  const listId = useId();
  const [isOpen, setIsOpen] = useState(false);
  const [query, setQuery] = useState('');
  const [hasTyped, setHasTyped] = useState(false);
  const [activeIndex, setActiveIndex] = useState(0);
  const { triggerRef, popoverRef, popoverPosition, portalContainer } =
    useFloatingPopoverPosition<HTMLInputElement>({
      open: isOpen,
      minWidth: 320,
      maxWidth: 640,
      maxHeight: 360,
      minHeight: 144,
    });
  const localEntriesByKey = useMemo(
    () => (providedEntriesByKey ? null : new Map(entries.map((entry) => [entry.entryKey, entry]))),
    [entries, providedEntriesByKey],
  );
  const entriesByKey = providedEntriesByKey ?? localEntriesByKey!;
  const suggestionsByKey = useMemo(
    () =>
      isOpen
        ? new Map(suggestions.map((suggestion) => [suggestion.entryKey, suggestion]))
        : new Map<string, CanonicalSuggestion>(),
    [isOpen, suggestions],
  );
  const selected = (selectedEntryKey ? entriesByKey.get(selectedEntryKey) : undefined) ?? null;
  const visibleEntries = useMemo(() => {
    if (!isOpen) return [];
    const trimmedQuery = hasTyped ? query.trim() : '';
    if (!trimmedQuery) {
      const suggested = suggestions
        .map((suggestion) => entriesByKey.get(suggestion.entryKey))
        .filter((entry): entry is CanonicalClassificationCatalogEntry => entry !== undefined);
      const suggestedKeySet = new Set(suggested.map((entry) => entry.entryKey));
      return [
        ...suggested,
        ...entries.filter((entry) => !suggestedKeySet.has(entry.entryKey)),
      ].slice(0, MAX_VISIBLE_RESULTS);
    }

    const normalizedQuery = trimmedQuery.toLocaleLowerCase();
    const ranks = entries
      .map((entry) => ({ entry, rank: searchRank(normalizedQuery, entry) }))
      .filter(
        (candidate): candidate is { entry: CanonicalClassificationCatalogEntry; rank: number } =>
          candidate.rank !== null,
      )
      .sort(
        (left, right) =>
          left.rank - right.rank ||
          Number(suggestionsByKey.has(right.entry.entryKey)) -
            Number(suggestionsByKey.has(left.entry.entryKey)) ||
          left.entry.name.localeCompare(right.entry.name),
      );
    return ranks.slice(0, MAX_VISIBLE_RESULTS).map((candidate) => candidate.entry);
  }, [entries, entriesByKey, hasTyped, isOpen, query, suggestions, suggestionsByKey]);
  const activeEntry = visibleEntries[activeIndex] ?? null;
  const hasManualOption = onSelectManual !== undefined && manualOptionLabel !== undefined;
  const activeManualOption = hasManualOption && activeIndex === visibleEntries.length;
  const optionCount = visibleEntries.length + Number(hasManualOption);

  const selectEntry = (entryKey: string) => {
    onSelect(entryKey);
    setQuery('');
    setHasTyped(false);
    setActiveIndex(0);
    setIsOpen(false);
  };

  const selectManual = () => {
    onSelectManual?.();
    setQuery('');
    setHasTyped(false);
    setActiveIndex(0);
    setIsOpen(false);
  };

  useEffect(() => {
    if (!isOpen) return;
    const closeOutside = (event: PointerEvent) => {
      const target = event.target as Node;
      if (triggerRef.current?.contains(target) || popoverRef.current?.contains(target)) return;
      setIsOpen(false);
    };
    document.addEventListener('pointerdown', closeOutside);
    return () => document.removeEventListener('pointerdown', closeOutside);
  }, [isOpen, popoverRef, triggerRef]);

  return (
    <div className="relative min-w-72">
      <input
        ref={triggerRef}
        aria-activedescendant={
          isOpen && activeEntry
            ? `${listId}-${activeEntry.entryKey}`
            : activeManualOption
              ? `${listId}-manual`
              : undefined
        }
        aria-autocomplete="list"
        aria-controls={listId}
        aria-expanded={isOpen}
        aria-haspopup="listbox"
        aria-label={ariaLabel}
        className="input input-bordered input-sm w-full"
        disabled={disabled}
        placeholder={selected?.name ?? searchPlaceholder}
        role="combobox"
        value={isOpen ? (hasTyped ? query : (selected?.name ?? '')) : (selected?.name ?? '')}
        onChange={(event) => {
          setHasTyped(true);
          setQuery(event.target.value);
          setActiveIndex(0);
          setIsOpen(true);
        }}
        onFocus={(event) => {
          setHasTyped(false);
          setQuery('');
          setActiveIndex(0);
          setIsOpen(true);
          event.currentTarget.select();
        }}
        onKeyDown={(event) => {
          if (event.key === 'ArrowDown') {
            event.preventDefault();
            setIsOpen(true);
            setActiveIndex((current) => Math.min(current + 1, Math.max(optionCount - 1, 0)));
          } else if (event.key === 'ArrowUp') {
            event.preventDefault();
            setIsOpen(true);
            setActiveIndex((current) => Math.max(current - 1, 0));
          } else if (event.key === 'Enter' && isOpen && activeEntry) {
            event.preventDefault();
            selectEntry(activeEntry.entryKey);
          } else if (event.key === 'Enter' && isOpen && activeManualOption) {
            event.preventDefault();
            selectManual();
          } else if (event.key === 'Escape') {
            event.preventDefault();
            setIsOpen(false);
            setHasTyped(false);
            setQuery('');
          } else if (event.key === 'Tab') {
            setIsOpen(false);
            setHasTyped(false);
          }
        }}
      />
      {isOpen &&
        popoverPosition &&
        createPortal(
          <div
            ref={popoverRef}
            className="fixed z-[calc(var(--workspace-layer-modal)+1)]"
            style={{
              left: popoverPosition.left,
              ...(popoverPosition.openAbove
                ? { bottom: popoverPosition.bottom }
                : { top: popoverPosition.top }),
              width: popoverPosition.width,
              maxHeight: popoverPosition.maxHeight,
            }}
          >
            <LiquidSurface
              liquidRole="overlay"
              className="w-full overflow-hidden rounded-box shadow-xl"
            >
              <ul
                className="menu flex w-full flex-col overflow-y-auto p-1"
                id={listId}
                role="listbox"
                style={{ maxHeight: popoverPosition.maxHeight }}
              >
                {visibleEntries.length === 0 && (
                  <li className="pointer-events-none px-3 py-2 text-sm opacity-60">{emptyLabel}</li>
                )}
                {visibleEntries.map((entry, index) => {
                  const suggestion = suggestionsByKey.get(entry.entryKey);
                  return (
                    <li key={entry.entryKey}>
                      <button
                        aria-selected={entry.entryKey === selectedEntryKey}
                        className={index === activeIndex ? 'active' : undefined}
                        id={`${listId}-${entry.entryKey}`}
                        role="option"
                        type="button"
                        onMouseDown={(event) => event.preventDefault()}
                        onMouseEnter={() => setActiveIndex(index)}
                        onClick={() => selectEntry(entry.entryKey)}
                      >
                        <ModThumbnail
                          gameId=""
                          thumbnailSrc={entry.thumbnailPath ?? null}
                          sizeClassName="size-10"
                          fallbackIcon={
                            <ImageIcon
                              size={16}
                              aria-hidden="true"
                              className="text-base-content/45"
                            />
                          }
                        />
                        <span className="flex min-w-0 flex-1 flex-col items-start gap-1">
                          <span className="truncate font-medium">{entry.name}</span>
                          <span className="flex flex-wrap gap-1 text-xs opacity-80">
                            <span className="badge badge-ghost badge-xs">
                              {categoryLabel(entry.category)}
                            </span>
                            {suggestion && (
                              <span className="badge badge-primary badge-xs">
                                {suggestion.confidencePercentage}%
                              </span>
                            )}
                            {entryMetadataLabels(entry).map((chip) => (
                              <span className="badge badge-outline badge-xs" key={chip}>
                                {chip}
                              </span>
                            ))}
                          </span>
                        </span>
                      </button>
                    </li>
                  );
                })}
                {hasManualOption && (
                  <li className="mt-1 border-t border-base-300 pt-1">
                    <button
                      aria-selected={false}
                      className={activeManualOption ? 'active' : undefined}
                      id={`${listId}-manual`}
                      role="option"
                      type="button"
                      onMouseDown={(event) => event.preventDefault()}
                      onMouseEnter={() => setActiveIndex(visibleEntries.length)}
                      onClick={selectManual}
                    >
                      <span className="flex min-w-0 flex-1 flex-col items-start gap-0.5">
                        <span className="font-medium">{manualOptionLabel}</span>
                        {manualOptionHint && (
                          <span className="text-xs opacity-60">{manualOptionHint}</span>
                        )}
                      </span>
                    </button>
                  </li>
                )}
              </ul>
            </LiquidSurface>
          </div>,
          portalContainer ?? document.body,
        )}
    </div>
  );
}
