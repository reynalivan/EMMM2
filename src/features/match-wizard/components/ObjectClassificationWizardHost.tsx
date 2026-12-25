import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { Search, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { commands } from '../../../shared/api/tauri/bindings';
import type {
  CanonicalClassificationCatalogEntry,
  GameSchema,
  ObjectClassificationPreviewItem,
} from '../../../shared/api/tauri/bindings.gen';
import { formatAppError } from '../../../shared/lib/appError';
import { resolveGameSchemaFromGames } from '@/shared/lib/gameSchema';
import { useDialogSync } from '@/shared/lib/hooks/useDialogSync';
import { toast } from '@/shared/ui/toast';
import { useAppStore } from '@/app/store';
import VirtualList from '@/shared/ui/components/ui/VirtualList';
import { publishQueryScopes } from '@/shared/lib/queryRefresh';
import {
  subscribeObjectClassificationWizard,
  type ObjectClassificationLaunchRequest,
} from '@/features/import-batches/@x/match-wizard';
import { ObjectClassificationRow } from './ObjectClassificationRow';

import {
  canonicalDecision,
  completeLaunch,
  manualDecision,
  type Draft,
  type LaunchOwner,
} from './objectClassificationModel';

export function ObjectClassificationWizardHost() {
  const { t } = useTranslation(['match_wizard', 'common']);
  const queryClient = useQueryClient();
  const activeGameId = useAppStore((state) => state.activeGameId);
  const [prevGameId, setPrevGameId] = useState(activeGameId);
  const [request, setRequest] = useState<ObjectClassificationLaunchRequest | null>(null);
  const [items, setItems] = useState<ObjectClassificationPreviewItem[]>([]);
  const [catalog, setCatalog] = useState<CanonicalClassificationCatalogEntry[]>([]);
  const [drafts, setDrafts] = useState<Record<string, Draft>>({});
  const [busy, setBusy] = useState(false);
  const [schema, setSchema] = useState<GameSchema | null>(null);
  const [disableAfterApply, setDisableAfterApply] = useState(false);
  const [searchQuery, setSearchQuery] = useState('');
  const dialogRef = useRef<HTMLDialogElement>(null);
  useDialogSync(dialogRef, Boolean(request));
  const launchGeneration = useRef(0);
  const activeGameIdRef = useRef(activeGameId);
  const activeLaunch = useRef<LaunchOwner | null>(null);
  const committingGeneration = useRef<number | null>(null);

  if (prevGameId !== activeGameId) {
    setPrevGameId(activeGameId);
    setRequest(null);
    setItems([]);
    setCatalog([]);
    setDrafts({});
    setSchema(null);
    setBusy(false);
    setDisableAfterApply(false);
    setSearchQuery('');
  }

  useEffect(() => {
    const previousGameId = activeGameIdRef.current;
    activeGameIdRef.current = activeGameId;
    if (previousGameId === activeGameId) return;
    launchGeneration.current += 1;
    const previous = activeLaunch.current;
    if (previous && committingGeneration.current !== previous.generation) {
      completeLaunch(previous, 'cancelled');
    }
    activeLaunch.current = null;
  }, [activeGameId]);

  const catalogByKey = useMemo(
    () => new Map(catalog.map((entry) => [entry.entryKey, entry])),
    [catalog],
  );

  const launch = useCallback(
    async (next: ObjectClassificationLaunchRequest) => {
      if (committingGeneration.current !== null) {
        next.onComplete?.('cancelled');
        return;
      }
      const previous = activeLaunch.current;
      if (previous && committingGeneration.current !== previous.generation) {
        completeLaunch(previous, 'cancelled');
      }
      const generation = ++launchGeneration.current;
      const owner: LaunchOwner = { generation, request: next, completed: false };
      activeLaunch.current = owner;
      setBusy(true);
      setRequest(next);
      setItems([]);
      setCatalog([]);
      setDrafts({});
      setSchema(null);
      setDisableAfterApply(false);
      setSearchQuery('');
      try {
        const [preview, entries, games] = await Promise.all([
          next.initialItems ??
            commands.previewObjectClassificationBatch({
              gameId: next.gameId,
              objectIds: next.objectIds,
            }),
          commands.listCanonicalClassificationCatalog(next.gameId),
          commands.getGames(),
        ]);
        if (launchGeneration.current !== generation) return;
        const nextSchema = await resolveGameSchemaFromGames(queryClient, next.gameId, games);
        if (launchGeneration.current !== generation) return;
        const catalogKeys = new Set(entries.map((entry) => entry.entryKey));
        setSchema(nextSchema);
        setItems(preview);
        setCatalog(entries);
        setDrafts(
          Object.fromEntries(
            preview.map((item) => [
              item.objectId,
              {
                selected: false,
                mode: 'canonical',
                canonicalEntryKey:
                  item.canonicalSuggestions.find((suggestion) =>
                    catalogKeys.has(suggestion.entryKey),
                  )?.entryKey ?? null,
                category: 'Other',
                subCategory: null,
                metadata: {},
              } satisfies Draft,
            ]),
          ),
        );
      } catch (error) {
        if (launchGeneration.current !== generation) return;
        toast.error(t('errors.launch', { error: formatAppError(error) }));
        setRequest(null);
        completeLaunch(owner, 'cancelled');
      } finally {
        if (launchGeneration.current === generation) setBusy(false);
      }
    },
    [queryClient, t],
  );

  useEffect(() => subscribeObjectClassificationWizard((next) => void launch(next)), [launch]);
  useEffect(
    () => () => {
      launchGeneration.current += 1;
      const active = activeLaunch.current;
      if (active && committingGeneration.current !== active.generation) {
        completeLaunch(active, 'cancelled');
      }
      activeLaunch.current = null;
    },
    [],
  );

  const filteredItems = useMemo(() => {
    const query = searchQuery.trim().toLowerCase();
    if (!query) return items;
    return items.filter(
      (item) =>
        item.objectName.toLowerCase().includes(query) ||
        item.currentCategory.toLowerCase().includes(query) ||
        item.sourcePath.toLowerCase().includes(query),
    );
  }, [items, searchQuery]);

  const selectedItems = useMemo(
    () =>
      items.filter((item) => {
        const draft = drafts[item.objectId];
        return draft?.selected && (draft.mode === 'manual' || draft.canonicalEntryKey !== null);
      }),
    [drafts, items],
  );
  const categoryLabel = useCallback(
    (category: string) => t(`categories.${category}`, { defaultValue: category }),
    [t],
  );

  const handleClose = () => {
    if (busy) return;
    setRequest(null);
    const owner = activeLaunch.current;
    if (owner?.generation === launchGeneration.current) completeLaunch(owner, 'cancelled');
  };

  if (!request) return null;

  const selectableFilteredItems = filteredItems.filter((item) => {
    const draft = drafts[item.objectId];
    return draft?.mode === 'manual' || Boolean(draft?.canonicalEntryKey);
  });
  const allFilteredSelected =
    selectableFilteredItems.length > 0 &&
    selectableFilteredItems.every((item) => drafts[item.objectId]?.selected);

  const toggleSelectAllFiltered = (checked: boolean) => {
    setDrafts((current) => {
      const next = { ...current };
      for (const item of selectableFilteredItems) {
        if (next[item.objectId]) {
          next[item.objectId] = { ...next[item.objectId], selected: checked };
        }
      }
      return next;
    });
  };

  const updateDraft = (objectId: string, update: (current: Draft) => Draft) => {
    setDrafts((current) => {
      const existing = current[objectId];
      if (!existing) return current;
      return {
        ...current,
        [objectId]: update(existing),
      };
    });
  };

  const selectAllHighConfidence = () => {
    const catalogKeys = new Set(catalog.map((entry) => entry.entryKey));
    setDrafts((current) =>
      Object.fromEntries(
        items.map((item) => {
          const suggestion = item.canonicalSuggestions[0];
          if (
            suggestion?.confidenceTier === 'high' &&
            suggestion.matchStatus === 'auto_matched' &&
            catalogKeys.has(suggestion.entryKey)
          ) {
            return [
              item.objectId,
              {
                ...current[item.objectId],
                selected: true,
                mode: 'canonical',
                canonicalEntryKey: suggestion.entryKey,
              } satisfies Draft,
            ];
          }
          return [item.objectId, current[item.objectId]];
        }),
      ),
    );
  };

  const apply = async () => {
    if (committingGeneration.current !== null || busy) return;
    const generation = launchGeneration.current;
    const owner = activeLaunch.current;
    if (!owner) return;
    committingGeneration.current = generation;
    setBusy(true);
    try {
      const result = await commands.applyObjectClassificationBatch({
        gameId: request.gameId,
        disableAfterApply,
        items: selectedItems.map((item) => {
          const draft = drafts[item.objectId];
          return {
            objectId: item.objectId,
            decision:
              draft.mode === 'canonical' && draft.canonicalEntryKey
                ? canonicalDecision(draft.canonicalEntryKey)
                : manualDecision(draft),
            fingerprint: item.fingerprint,
          };
        }),
      });
      await publishQueryScopes(queryClient, [
        'workspaceViewModel',
        'objectRows',
        'objectCounts',
        'folderMetadata',
        'dashboard',
      ]);
      const inCurrentScope =
        launchGeneration.current === generation &&
        (activeGameIdRef.current === null ||
          activeGameIdRef.current === undefined ||
          activeGameIdRef.current === owner.request.gameId);
      if (inCurrentScope) {
        toast.success(
          t('classification_applied', {
            count: result.applied,
            mods: result.childModsUpdated,
          }),
        );
        if (result.disableWarning) toast.warning(result.disableWarning);
        setRequest(null);
      }
      completeLaunch(owner, 'applied');
    } catch (error) {
      const inCurrentScope =
        launchGeneration.current === generation &&
        (activeGameIdRef.current === null ||
          activeGameIdRef.current === undefined ||
          activeGameIdRef.current === owner.request.gameId);
      if (inCurrentScope) {
        toast.error(t('errors.commit', { error: formatAppError(error) }));
      }
      if (launchGeneration.current !== generation) completeLaunch(owner, 'cancelled');
    } finally {
      if (committingGeneration.current === generation) committingGeneration.current = null;
      if (launchGeneration.current === generation) setBusy(false);
    }
  };

  const ignoreSuggestion = async (objectId: string) => {
    if (committingGeneration.current !== null || busy) return;
    const ignoredRequest = request;
    if (!ignoredRequest?.onIgnore) return;
    const generation = launchGeneration.current;
    setBusy(true);
    try {
      await ignoredRequest.onIgnore(objectId);
      if (
        launchGeneration.current === generation &&
        activeLaunch.current?.request === ignoredRequest
      ) {
        setItems((current) => current.filter((item) => item.objectId !== objectId));
        setDrafts((current) => {
          const next = { ...current };
          delete next[objectId];
          return next;
        });
      }
    } catch (error) {
      if (
        launchGeneration.current === generation &&
        activeLaunch.current?.request === ignoredRequest
      ) {
        toast.error(t('errors.commit', { error: formatAppError(error) }));
      }
    } finally {
      if (
        launchGeneration.current === generation &&
        activeLaunch.current?.request === ignoredRequest
      ) {
        setBusy(false);
      }
    }
  };

  return (
    <dialog
      ref={dialogRef}
      className="modal modal-bottom sm:modal-middle"
      aria-label={t('classification_title')}
      onCancel={(event) => {
        event.preventDefault();
        handleClose();
      }}
    >
      <div className="modal-box flex h-[85vh] w-[min(96vw,74rem)] max-w-6xl flex-col border border-base-content/10 bg-base-100 shadow-none">
        <div className="flex items-start justify-between gap-4">
          <div className="min-w-0">
            <h2 className="text-xl font-bold">{t('classification_title')}</h2>
            <p className="text-sm text-base-content/65">{t('classification_no_move')}</p>
          </div>
          <button
            type="button"
            className="btn btn-sm btn-circle btn-ghost shrink-0"
            disabled={busy}
            onClick={handleClose}
            aria-label={t('common:actions.close')}
          >
            <X size={16} />
          </button>
        </div>

        {items.length > 1 && (
          <div className="mt-3 flex flex-wrap items-center justify-between gap-2">
            <label className="input input-sm input-bordered flex w-full items-center gap-2 sm:max-w-xs">
              <Search size={14} className="shrink-0 opacity-60" aria-hidden="true" />
              <input
                type="search"
                className="grow bg-transparent"
                value={searchQuery}
                onChange={(event) => setSearchQuery(event.target.value)}
                placeholder={t('search_placeholder')}
              />
            </label>
            <button
              type="button"
              className="btn btn-sm btn-outline"
              disabled={busy}
              onClick={selectAllHighConfidence}
            >
              {t('classification_select_high_confidence')}
            </button>
          </div>
        )}

        <div className="mt-3 flex min-h-0 flex-1 flex-col overflow-x-auto overflow-y-hidden rounded-box border border-base-300">
          {busy && items.length === 0 ? (
            <div
              role="status"
              aria-live="polite"
              aria-busy="true"
              className="flex min-h-64 flex-1 flex-col items-center justify-center gap-4 px-6 py-10 text-center"
            >
              <span
                className="loading loading-spinner loading-md text-primary"
                aria-hidden="true"
              />
              <div className="space-y-1">
                <p className="text-sm font-semibold text-base-content">
                  {t('analyzing', 'Scanning and analyzing folders…')}
                </p>
                <p className="text-xs text-base-content/55">
                  {t(
                    'classification_loading_hint',
                    'Finding matching characters and weapons in your library…',
                  )}
                </p>
              </div>
              <div className="mt-2 w-full max-w-md space-y-2" aria-hidden="true">
                {[0, 1, 2].map((idx) => (
                  <div
                    key={idx}
                    className="flex items-center gap-3 rounded-lg border border-base-content/8 bg-base-200/35 px-3 py-2"
                  >
                    <div className="skeleton h-4 w-4 rounded motion-reduce:animate-none" />
                    <div className="skeleton h-3.5 flex-1 rounded motion-reduce:animate-none" />
                    <div className="skeleton h-3.5 w-20 rounded motion-reduce:animate-none" />
                  </div>
                ))}
              </div>
            </div>
          ) : (
            <>
              <div
                className="grid min-w-[40rem] grid-cols-[2.75rem_minmax(12rem,0.9fr)_minmax(20rem,1.6fr)] items-center gap-3 border-b border-base-300 bg-base-200 px-3 py-2 text-xs font-medium text-base-content/65"
                role="row"
              >
                <div className="flex items-center justify-center" role="columnheader">
                  <input
                    type="checkbox"
                    className="checkbox checkbox-xs"
                    aria-label={t('classification_select')}
                    disabled={busy || selectableFilteredItems.length === 0}
                    checked={allFilteredSelected}
                    onChange={(event) => toggleSelectAllFiltered(event.target.checked)}
                  />
                </div>
                <div role="columnheader">{t('columns.source')}</div>
                <div role="columnheader">{t('columns.canonical')}</div>
              </div>
              <VirtualList
                ariaLabel={t('classification_title')}
                className="min-h-0 min-w-[40rem] flex-1"
                contentClassName="p-0"
                estimateSize={() => 100}
                getItemKey={(item) => item.objectId}
                items={filteredItems}
                renderItem={(item) => (
                  <ObjectClassificationRow
                    item={item}
                    draft={drafts[item.objectId]}
                    catalog={catalog}
                    catalogByKey={catalogByKey}
                    schema={schema}
                    busy={busy}
                    canIgnore={Boolean(request.onIgnore)}
                    categoryLabel={categoryLabel}
                    onUpdateDraft={updateDraft}
                    onIgnore={(objectId) => void ignoreSuggestion(objectId)}
                  />
                )}
              />
            </>
          )}
        </div>
        <footer className="mt-4 flex shrink-0 flex-col gap-3 border-t border-base-300 pt-3">
          <label
            className="flex w-fit cursor-pointer items-center gap-2 text-xs text-base-content/75"
            title={t('classification_disable_help')}
          >
            <input
              type="checkbox"
              className="checkbox checkbox-xs"
              checked={disableAfterApply}
              disabled={busy}
              onChange={(event) => setDisableAfterApply(event.target.checked)}
            />
            <span className="font-medium">{t('classification_disable_after_apply')}</span>
          </label>
          <div className="flex flex-col gap-2 sm:flex-row sm:items-center sm:justify-between">
            <p aria-live="polite" className="text-sm text-base-content/65">
              {selectedItems.length === 0
                ? t('classification_footer_pending')
                : t('classification_footer_ready', { count: selectedItems.length })}
            </p>
            <div className="flex justify-end gap-2">
              <button className="btn btn-ghost" disabled={busy} onClick={handleClose}>
                {t('common:actions.cancel')}
              </button>
              <button
                className="btn btn-primary gap-2"
                disabled={busy || selectedItems.length === 0}
                onClick={() => void apply()}
              >
                {busy && items.length > 0 && (
                  <span className="loading loading-spinner loading-xs" aria-hidden="true" />
                )}
                {t('classification_apply_selected', { count: selectedItems.length })}
              </button>
            </div>
          </div>
        </footer>
      </div>
      <form method="dialog" className="modal-backdrop">
        <button type="button" tabIndex={-1} aria-hidden="true" onClick={handleClose}>
          {t('common:actions.close')}
        </button>
      </form>
    </dialog>
  );
}
