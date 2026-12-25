import { useEffect, useMemo, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { ChevronDown, Image, Search } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { ModThumbnail } from '@/entities/mod';
import type {
  DestinationSuggestion,
  ImportBatch,
  ImportDecision,
  ImportItem,
} from '../../../shared/api/tauri/bindings.gen';
import type { ObjectSummary } from '@/entities/game-object';
import { destinationDecision } from '../utils/importBatchDecision';
import {
  confidenceBadgeClass,
  effectiveMatchMethod,
  resolveDisplayedDestination,
} from '../utils/importBatchDisplay';
import { LiquidSurface } from '@/shared/ui/liquid';
import { useFloatingPopoverPosition } from './useFloatingPopoverPosition';

type Props = {
  batch: ImportBatch;
  item: ImportItem;
  objects: ObjectSummary[];
  objectById?: Map<string, ObjectSummary>;
  busy: boolean;
  openRequestToken?: number;
  onChooseDestination: (
    item: ImportItem,
    suggestion: DestinationSuggestion,
    decision: ImportDecision,
  ) => Promise<boolean | void>;
  onChooseManualTarget: (
    item: ImportItem,
    objectId: string,
    decision?: ImportDecision,
  ) => Promise<boolean | void>;
};

export function ImportBatchWizardDestinationPanel({
  batch,
  busy,
  openRequestToken = 0,
  item,
  objects,
  objectById: providedObjectById,
  onChooseDestination,
  onChooseManualTarget,
}: Props) {
  const { t } = useTranslation('match_wizard');
  const containerRef = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState('');
  const { triggerRef, popoverRef, popoverPosition, portalContainer } =
    useFloatingPopoverPosition<HTMLButtonElement>({
      open,
      minWidth: 280,
      maxWidth: 384,
      maxHeight: 384,
      minHeight: 160,
    });
  const fallbackObjectById = useMemo(
    () => (providedObjectById ? null : new Map(objects.map((object) => [object.id, object]))),
    [objects, providedObjectById],
  );
  const objectById = providedObjectById ?? fallbackObjectById!;
  const suggestions = item.destinationSuggestions;
  const { displayedSuggestion } = resolveDisplayedDestination(item);
  const selectedObject = item.destinationObjectId
    ? (objectById.get(item.destinationObjectId) ?? null)
    : displayedSuggestion?.objectId
      ? (objectById.get(displayedSuggestion.objectId) ?? null)
      : null;
  const selectedName =
    selectedObject?.name ??
    displayedSuggestion?.folderName ??
    destinationFolderName(item.destinationPath);
  const suggestionByObjectId = useMemo(
    () =>
      open
        ? new Map(
            suggestions.flatMap((suggestion) =>
              suggestion.objectId ? [[suggestion.objectId, suggestion] as const] : [],
            ),
          )
        : new Map<string, DestinationSuggestion>(),
    [open, suggestions],
  );
  const normalizedQuery = query.trim().toLocaleLowerCase();
  const filteredSuggestions = useMemo(() => {
    if (!open) return [];
    const potentialSuggestions = suggestions.filter(
      (suggestion) =>
        suggestion.kind !== 'existing_object' || suggestion.confidencePercentage >= 45,
    );
    return potentialSuggestions.filter((suggestion) => {
      if (!normalizedQuery) return true;
      const object = suggestion.objectId ? objectById.get(suggestion.objectId) : null;
      return [suggestion.folderName, object?.name, object?.object_type]
        .filter(Boolean)
        .join(' ')
        .toLocaleLowerCase()
        .includes(normalizedQuery);
    });
  }, [normalizedQuery, objectById, open, suggestions]);
  const allObjects = useMemo(() => {
    if (!open) return [];
    const suggestedIds = new Set(
      filteredSuggestions
        .map((suggestion) => suggestion.objectId)
        .filter((id): id is string => Boolean(id)),
    );
    return objects
      .filter((object) => {
        if (suggestedIds.has(object.id)) return false;
        if (!normalizedQuery) return true;
        return [object.name, object.object_type, object.tags]
          .join(' ')
          .toLocaleLowerCase()
          .includes(normalizedQuery);
      })
      .sort((a, b) => {
        const confidenceDifference =
          (suggestionByObjectId.get(b.id)?.confidencePercentage ?? 0) -
          (suggestionByObjectId.get(a.id)?.confidencePercentage ?? 0);
        return confidenceDifference || a.name.localeCompare(b.name);
      })
      .slice(0, 50);
  }, [filteredSuggestions, normalizedQuery, objects, open, suggestionByObjectId]);

  useEffect(() => {
    if (!open) return;
    const closeOutside = (event: MouseEvent) => {
      const target = event.target as Node;
      if (!containerRef.current?.contains(target) && !popoverRef.current?.contains(target)) {
        setOpen(false);
        setQuery('');
      }
    };
    const closeOnEscape = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault();
        setOpen(false);
        setQuery('');
        triggerRef.current?.focus();
      }
    };
    document.addEventListener('mousedown', closeOutside);
    document.addEventListener('keydown', closeOnEscape);
    return () => {
      document.removeEventListener('mousedown', closeOutside);
      document.removeEventListener('keydown', closeOnEscape);
    };
  }, [open, popoverRef, triggerRef]);

  useEffect(() => {
    if (openRequestToken > 0) setOpen(true);
  }, [openRequestToken]);

  const chooseSuggestion = async (suggestion: DestinationSuggestion) => {
    if (busy) return;
    const saved = await onChooseDestination(
      item,
      suggestion,
      destinationDecision(batch, suggestion),
    );
    if (saved !== false) {
      setOpen(false);
      setQuery('');
    }
  };

  const chooseObject = async (objectId: string) => {
    if (busy) return;
    const saved = await onChooseManualTarget(item, objectId);
    if (saved !== false) {
      setOpen(false);
      setQuery('');
    }
  };

  const formatObjectType = (objectType: string | null | undefined): string | null => {
    if (!objectType || objectType === 'Other') return null;
    return t(`categories.${objectType}`, { defaultValue: objectType });
  };
  const triggerType = formatObjectType(selectedObject?.object_type);
  const subtext =
    triggerType ?? (!selectedObject && !displayedSuggestion ? t('destination.search_hint') : null);

  return (
    <div ref={containerRef} className="min-w-0">
      <button
        ref={triggerRef}
        type="button"
        className="workspace-interactive flex h-11 w-full items-center gap-2 rounded-lg border border-base-300 bg-base-100 px-2 text-left hover:border-primary focus-visible:outline focus-visible:outline-2 focus-visible:outline-primary focus-visible:outline-offset-2"
        disabled={busy || !['awaiting_destination', 'ready', 'skipped'].includes(item.status)}
        onClick={() => setOpen((current) => !current)}
        aria-expanded={open}
      >
        <DestinationAvatar object={selectedObject} />
        <span className="min-w-0 flex-1">
          <span className="block truncate text-sm font-semibold">
            {selectedName ?? t('no_destination')}
          </span>
          {subtext && (
            <span className="block truncate text-xs text-base-content/55">{subtext}</span>
          )}
        </span>
        <ChevronDown size={15} className="shrink-0 text-base-content/45" aria-hidden="true" />
      </button>

      {open &&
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
              className="w-full overflow-hidden rounded-xl border border-base-content/10 shadow-sm"
            >
              <div className="border-b border-base-content/10 p-2">
                <label className="input input-sm input-bordered flex w-full items-center gap-2">
                  <Search size={14} className="shrink-0 text-base-content/45" aria-hidden="true" />
                  <input
                    className="min-w-0 grow bg-transparent"
                    value={query}
                    onChange={(event) => setQuery(event.target.value)}
                    placeholder={t('destination.search_placeholder')}
                    autoFocus
                  />
                </label>
              </div>
              <div
                className="overflow-y-auto px-1.5 pb-1.5"
                style={{ maxHeight: Math.max(96, popoverPosition.maxHeight - 53) }}
              >
                {filteredSuggestions.length > 0 && (
                  <DestinationGroupLabel>{t('destination.potential')}</DestinationGroupLabel>
                )}
                {filteredSuggestions.map((suggestion) => {
                  const object = suggestion.objectId
                    ? (objectById.get(suggestion.objectId) ?? null)
                    : null;
                  return (
                    <button
                      key={`${suggestion.kind}:${suggestion.objectId ?? suggestion.canonicalEntryKey}`}
                      type="button"
                      disabled={busy}
                      className="workspace-interactive flex w-full items-center gap-2 rounded-lg px-2 py-2 text-left hover:bg-base-200 focus-visible:outline focus-visible:outline-2 focus-visible:outline-primary focus-visible:outline-offset-1"
                      onClick={() => void chooseSuggestion(suggestion)}
                    >
                      <DestinationAvatar object={object} />
                      <span className="min-w-0 flex-1">
                        <span className="block truncate text-sm font-semibold">
                          {object?.name ?? suggestion.folderName}
                        </span>
                        {(() => {
                          const rowSubtext =
                            formatObjectType(object?.object_type) ??
                            t(`match_methods.${effectiveMatchMethod(suggestion)}`);
                          return (
                            <span className="block truncate text-xs text-base-content/60">
                              {rowSubtext}
                            </span>
                          );
                        })()}
                      </span>
                      <span
                        className={`badge badge-sm tabular-nums ${confidenceBadgeClass(
                          suggestion.confidenceTier,
                        )}`}
                      >
                        {suggestion.confidencePercentage}%
                      </span>
                    </button>
                  );
                })}

                {allObjects.length > 0 && (
                  <DestinationGroupLabel>{t('destination.all')}</DestinationGroupLabel>
                )}
                {allObjects.map((object) => {
                  const suggestion = suggestionByObjectId.get(object.id);
                  return (
                    <button
                      key={object.id}
                      type="button"
                      disabled={busy}
                      className="workspace-interactive flex w-full items-center gap-2 rounded-lg px-2 py-2 text-left hover:bg-base-200 focus-visible:outline focus-visible:outline-2 focus-visible:outline-primary focus-visible:outline-offset-1"
                      onClick={() => void chooseObject(object.id)}
                    >
                      <DestinationAvatar object={object} />
                      <span className="min-w-0 flex-1">
                        <span className="block truncate text-sm font-medium">{object.name}</span>
                        {(() => {
                          const typeLabel = formatObjectType(object.object_type);
                          const methodLabel = suggestion
                            ? t(`match_methods.${effectiveMatchMethod(suggestion)}`)
                            : null;
                          const rowSubtext = [typeLabel, methodLabel].filter(Boolean).join(' · ');
                          return rowSubtext ? (
                            <span className="block truncate text-xs text-base-content/60">
                              {rowSubtext}
                            </span>
                          ) : null;
                        })()}
                      </span>
                      {suggestion && (
                        <span
                          className={`badge badge-sm tabular-nums ${confidenceBadgeClass(
                            suggestion.confidenceTier,
                          )}`}
                        >
                          {suggestion.confidencePercentage}%
                        </span>
                      )}
                    </button>
                  );
                })}
                {allObjects.length === 50 && (
                  <p className="px-3 py-2 text-center text-[11px] text-base-content/50">
                    {t('destination.search_hint')}
                  </p>
                )}
                {filteredSuggestions.length === 0 && allObjects.length === 0 && (
                  <p className="px-3 py-6 text-center text-sm text-base-content/50">
                    {t('destination.no_results')}
                  </p>
                )}
              </div>
            </LiquidSurface>
          </div>,
          portalContainer ?? document.body,
        )}
    </div>
  );
}

function DestinationGroupLabel({ children }: { children: string }) {
  return (
    <p className="sticky -top-px z-10 -mx-1.5 bg-base-100 px-3 py-2 text-xs font-medium text-base-content/60 shadow-[0_1px_0_hsl(var(--bc)/0.08)]">
      {children}
    </p>
  );
}

function destinationFolderName(path: string | null): string | null {
  if (!path) return null;
  return (
    path
      .replace(/[\\/]+$/, '')
      .split(/[\\/]/)
      .pop() ?? path
  );
}

function DestinationAvatar({ object }: { object: ObjectSummary | null }) {
  return (
    <ModThumbnail
      gameId=""
      thumbnailSrc={object?.thumbnail_path ?? null}
      sizeClassName="h-8 w-8 rounded-lg"
      fallbackIcon={<Image size={15} aria-hidden="true" className="text-base-content/35" />}
    />
  );
}
