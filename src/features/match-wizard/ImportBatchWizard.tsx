'use no memo';

import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useVirtualizer } from '@tanstack/react-virtual';
import { ListChecks, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type {
  BundleFolderKind,
  DestinationSuggestion,
  GameSchema,
  ImportBatch,
  ImportBatchReport,
  ImportDecision,
  ImportItem,
  ImportSourcePreview,
  JsonValue,
  SetImportItemDecisionInput,
  StableCategory,
} from '../../shared/api/tauri/bindings.gen';
import type { ObjectSummary } from '@/entities/game-object';
import { ImportBatchWizardFooter } from './components/ImportBatchWizardFooter';
import { ImportBatchWizardItemRow } from './components/ImportBatchWizardItemRow';
import { ImportBatchWizardResult } from './components/ImportBatchWizardResult';
import { ImportBatchWizardToolbar } from './components/ImportBatchWizardToolbar';
import { useImportBatchBulkActions } from './hooks/useImportBatchBulkActions';
import { useDialogSync } from '@/shared/lib/hooks/useDialogSync';

import {
  destinationMatch,
  filterMatches,
  initiallySelectedItemIds,
  isErrorItem,
  isUnresolved,
  needsMetadataRecovery,
  reviewWeight,
  type ConfidenceFilter,
  type SortMode,
} from './importBatchWizardModel';

function hasReplacesModId(item: ImportItem): boolean {
  const meta = item.sourceMetadata;
  if (!meta || typeof meta !== 'object' || Array.isArray(meta)) return false;
  const gb = (meta as { [key: string]: JsonValue | undefined }).gamebanana;
  if (!gb || typeof gb !== 'object' || Array.isArray(gb)) return false;
  const replacesModId = (gb as { [key: string]: JsonValue | undefined }).replacesModId;
  return typeof replacesModId === 'string' && replacesModId.trim().length > 0;
}

type Props = {
  batch: ImportBatch;
  schema: GameSchema | null;
  objects: ObjectSummary[];
  busyItemId: string | null;
  report: ImportBatchReport | null;
  onClassify: (
    item: ImportItem,
    category: StableCategory,
    subCategory: string | null,
    metadata: JsonValue,
  ) => Promise<boolean | void>;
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
  onSkip: (item: ImportItem) => Promise<boolean | void>;
  onRename: (item: ImportItem, plannedName: string) => Promise<boolean | void>;
  onRetry: (item: ImportItem) => Promise<boolean | void>;
  onOpenInExplorer: (item: ImportItem) => Promise<void>;
  onOpenDestination?: (item: ImportItem) => Promise<void>;
  onLoadSourcePreview?: (item: ImportItem) => Promise<ImportSourcePreview>;
  onCommit: (relinkCollectionReferences?: boolean) => Promise<void>;
  relinkCollectionReferences?: boolean;
  onRelinkCollectionReferencesChange?: (next: boolean) => void;
  onCancel: () => Promise<void>;
  onClose: () => void;
  onReviewRemaining?: () => void;
  onRunBulkUpdates?: (operation: () => Promise<void>) => Promise<void>;
  onChooseDecisionsBatch?: (decisions: SetImportItemDecisionInput[]) => Promise<boolean | void>;
  frameworkKindsByItemId?: Record<string, BundleFolderKind>;
};

export function ImportBatchWizard({
  batch,
  schema,
  objects,
  busyItemId,
  report,
  onCancel,
  onClassify,
  onChooseDestination,
  onChooseManualTarget,
  onClose,
  onReviewRemaining,
  onRunBulkUpdates,
  onChooseDecisionsBatch,
  onCommit,
  relinkCollectionReferences,
  onRelinkCollectionReferencesChange,
  onLoadSourcePreview,
  onOpenDestination,
  onOpenInExplorer,
  onRename,
  onRetry,
  onSkip,
  frameworkKindsByItemId,
}: Props) {
  const { t } = useTranslation(['match_wizard', 'common']);
  const [prevBatchId, setPrevBatchId] = useState(batch.id);
  const [filter, setFilter] = useState<ConfidenceFilter>('all');
  const [search, setSearch] = useState('');
  const [localRelinkCollections, setLocalRelinkCollections] = useState(false);
  if (prevBatchId !== batch.id) {
    setPrevBatchId(batch.id);
    setFilter('all');
    setSearch('');
    setLocalRelinkCollections(false);
  }
  const relinkCollections = relinkCollectionReferences ?? localRelinkCollections;
  const setRelinkCollections = (next: boolean) => {
    setLocalRelinkCollections(next);
    onRelinkCollectionReferencesChange?.(next);
  };
  const hasReplacementItems = useMemo(() => batch.items.some(hasReplacesModId), [batch.items]);
  const [sort, setSort] = useState<SortMode>('review');
  const [committing, setCommitting] = useState(false);
  const commitInFlight = useRef(false);
  const selectedBatchId = useRef(batch.id);
  const [selected, setSelected] = useState<Set<string>>(() =>
    initiallySelectedItemIds(batch.items),
  );
  const hasSeededDefaultSelection = useRef(selected.size > 0);
  const listRef = useRef<HTMLDivElement>(null);
  const baseProcessing =
    committing || busyItemId !== null || batch.status === 'draft' || batch.status === 'analyzing';
  const terminal = ['done', 'cancelled'].includes(batch.status);
  const {
    readyItems,
    recoveryItems,
    unresolvedItems,
    failedItems,
    skippedCount,
    errorCount,
    filterCounts,
  } = useMemo(() => {
    const ready: ImportItem[] = [];
    const recovery: ImportItem[] = [];
    const unresolved: ImportItem[] = [];
    const failed: ImportItem[] = [];
    let skipped = 0;
    let errors = 0;
    const counts: Record<ConfidenceFilter, number> = {
      all: batch.items.length,
      high: 0,
      medium: 0,
      low: 0,
      no_match: 0,
      errors: 0,
    };

    for (const item of batch.items) {
      if (item.status === 'ready') ready.push(item);
      if (needsMetadataRecovery(item)) recovery.push(item);
      if (isUnresolved(item)) unresolved.push(item);
      if (item.status === 'failed') failed.push(item);
      if (item.status === 'skipped') skipped += 1;
      if (isErrorItem(item)) {
        errors += 1;
        counts.errors += 1;
      } else {
        const { tier } = destinationMatch(item);
        counts[tier] += 1;
      }
    }

    return {
      readyItems: ready,
      recoveryItems: recovery,
      unresolvedItems: unresolved,
      failedItems: failed,
      skippedCount: skipped,
      errorCount: errors,
      filterCounts: counts,
    };
  }, [batch.items]);
  const actionableItems = recoveryItems.length > 0 ? recoveryItems : readyItems;
  const toggleSelected = useCallback((itemId: string) => {
    setSelected((previous) => {
      const next = new Set(previous);
      if (next.has(itemId)) next.delete(itemId);
      else next.add(itemId);
      return next;
    });
  }, []);
  const objectById = useMemo(
    () => new Map(objects.map((object) => [object.id, object])),
    [objects],
  );
  const itemById = useMemo(
    () => new Map(batch.items.map((candidate) => [candidate.id, candidate])),
    [batch.items],
  );
  const normalizedSearch = search.trim().toLocaleLowerCase();

  const visibleItems = useMemo(() => {
    const items = batch.items
      .filter((item) => filterMatches(item, filter))
      .filter((item) => {
        if (!normalizedSearch) return true;
        return [item.plannedName, item.sourcePath]
          .join(' ')
          .toLocaleLowerCase()
          .includes(normalizedSearch);
      });
    return [...items].sort((left, right) => {
      if (sort === 'confidence_desc') {
        return (
          destinationMatch(right).confidencePercentage - destinationMatch(left).confidencePercentage
        );
      }
      if (sort === 'name') return left.plannedName.localeCompare(right.plannedName);
      return (
        reviewWeight(left) - reviewWeight(right) ||
        destinationMatch(left).confidencePercentage - destinationMatch(right).confidencePercentage
      );
    });
  }, [batch.items, filter, normalizedSearch, sort]);

  const visibleIds = useMemo(() => visibleItems.map((item) => item.id), [visibleItems]);
  // TanStack Virtual exposes imperative methods that React Compiler cannot safely memoize.
  // eslint-disable-next-line react-hooks/incompatible-library
  const rowVirtualizer = useVirtualizer({
    count: visibleItems.length,
    getScrollElement: () => listRef.current,
    estimateSize: () => 112,
    overscan: 8,
  });
  const dialogRef = useRef<HTMLDialogElement>(null);
  const showingResult = Boolean(report && report.batchId === batch.id);
  useDialogSync(dialogRef, !showingResult);
  const virtualRows = rowVirtualizer.getVirtualItems();
  const firstVirtualRow = virtualRows[0];
  const lastVirtualRow = virtualRows[virtualRows.length - 1];
  const bottomSpacer = lastVirtualRow ? rowVirtualizer.getTotalSize() - lastVirtualRow.end : 0;
  const allVisibleSelected =
    visibleIds.length > 0 && visibleIds.every((itemId) => selected.has(itemId));
  const isMultiItem = batch.items.length > 1;
  const headerSummary =
    batch.items.length === 1 && unresolvedItems.length === 1
      ? t('summary.single_needs_review')
      : [
          t('summary.items', { count: batch.items.length }),
          unresolvedItems.length > 0 &&
            t('summary.needs_review', { count: unresolvedItems.length }),
          readyItems.length > 0 && t('summary.ready', { count: readyItems.length }),
          skippedCount > 0 && t('summary.skipped', { count: skippedCount }),
          errorCount > 0 && t('summary.errors', { count: errorCount }),
        ]
          .filter((part): part is string => Boolean(part))
          .join(' · ');

  useEffect(() => {
    const currentIds = new Set(batch.items.map((item) => item.id));
    setSelected((previous) => {
      const currentSelection = new Set([...previous].filter((itemId) => currentIds.has(itemId)));
      if (selectedBatchId.current !== batch.id) {
        selectedBatchId.current = batch.id;
        const defaultSelection = initiallySelectedItemIds(batch.items);
        hasSeededDefaultSelection.current = defaultSelection.size > 0;
        return defaultSelection;
      }

      if (hasSeededDefaultSelection.current) return currentSelection;
      const defaultSelection = initiallySelectedItemIds(batch.items);
      if (defaultSelection.size === 0) return currentSelection;

      hasSeededDefaultSelection.current = true;
      return new Set([...currentSelection, ...defaultSelection]);
    });
  }, [batch.id, batch.items]);

  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog || report || !isMultiItem) return;
    const handleShortcut = (event: KeyboardEvent) => {
      const target = event.target;
      if (
        (target instanceof Element &&
          target.matches('input, textarea, select, [contenteditable="true"]')) ||
        !(event.ctrlKey || event.metaKey) ||
        event.key.toLocaleLowerCase() !== 'a'
      ) {
        return;
      }
      event.preventDefault();
      if (event.shiftKey) setSelected(new Set());
      else setSelected(new Set(visibleIds));
    };
    dialog.addEventListener('keydown', handleShortcut);
    return () => dialog.removeEventListener('keydown', handleShortcut);
  }, [isMultiItem, report, showingResult, visibleIds]);

  const selectAllVisible = () => setSelected(new Set(visibleIds));
  const selectNone = () => setSelected(new Set());

  const { bulkBusy, bulkProceed, bulkSkip, skipFailed } = useImportBatchBulkActions({
    batch,
    selected,
    setSelected,
    failedItems,
    processing: baseProcessing,
    onChooseDestination,
    onChooseManualTarget,
    onSkip,
    onRunBulkUpdates,
    onChooseDecisionsBatch,
  });
  const processing = baseProcessing || bulkBusy;
  const blockingProcessing =
    committing || bulkBusy || batch.status === 'draft' || batch.status === 'analyzing';

  const commit = async () => {
    if (commitInFlight.current) return;
    commitInFlight.current = true;
    setCommitting(true);
    try {
      await onCommit(hasReplacementItems && relinkCollections);
    } finally {
      commitInFlight.current = false;
      setCommitting(false);
    }
  };

  if (report && report.batchId === batch.id) {
    return (
      <ImportBatchWizardResult
        batch={batch}
        report={report}
        onClose={onClose}
        onReviewRemaining={onReviewRemaining}
      />
    );
  }

  return (
    <dialog
      ref={dialogRef}
      className="modal modal-bottom sm:modal-middle"
      aria-labelledby="match-wizard-title"
      onCancel={(event) => {
        event.preventDefault();
        if (!processing) onClose();
      }}
    >
      <div
        className={`modal-box flex max-h-[min(92vh,58rem)] flex-col border border-base-content/10 bg-base-200 p-0 shadow-none ${
          isMultiItem ? 'w-[min(96vw,80rem)] max-w-[80rem]' : 'w-[min(96vw,56rem)] max-w-4xl'
        }`}
      >
        <header className="flex items-start justify-between gap-4 border-b border-base-300 px-5 py-3">
          <div className="min-w-0">
            <div className="flex items-center gap-2">
              <span className="grid h-7 w-7 shrink-0 place-items-center rounded-lg bg-primary/15 text-primary">
                <ListChecks size={18} aria-hidden="true" />
              </span>
              <h2 id="match-wizard-title" className="truncate text-lg font-bold">
                {t('review_title')}
              </h2>
            </div>
            <p className="mt-0.5 text-xs text-base-content/60">{headerSummary}</p>
          </div>
          <button
            type="button"
            className="btn btn-ghost btn-square btn-sm"
            onClick={onClose}
            disabled={processing}
            aria-label={t('common:actions.close')}
          >
            <X size={18} />
          </button>
        </header>

        {blockingProcessing ? (
          <div className="grid min-h-72 flex-1 place-items-center">
            <div className="text-center">
              <span className="loading loading-spinner loading-lg text-primary" />
              <p className="mt-3 text-sm text-base-content/70">
                {t(committing ? 'importing' : 'analyzing')}
              </p>
            </div>
          </div>
        ) : (
          <>
            {(isMultiItem || failedItems.length > 0) && (
              <ImportBatchWizardToolbar
                search={search}
                onSearchChange={setSearch}
                sort={sort}
                onSortChange={setSort}
                filter={filter}
                onFilterChange={setFilter}
                filterCounts={filterCounts}
                failedCount={failedItems.length}
                selectedCount={selected.size}
                actionsDisabled={busyItemId !== null || processing}
                onSkipFailed={() => void skipFailed()}
                onBulkProceed={() => void bulkProceed()}
                onBulkSkip={() => void bulkSkip()}
              />
            )}

            <div ref={listRef} className="min-h-0 flex-1 overflow-auto px-5 py-3">
              <div className="overflow-visible rounded-xl border border-base-300 bg-base-100">
                <table
                  className={`table table-fixed table-sm w-full ${
                    isMultiItem ? 'min-w-[48rem]' : 'min-w-0'
                  }`}
                >
                  <colgroup>
                    {isMultiItem && <col className="w-10" />}
                    <col className={isMultiItem ? 'w-[34%]' : 'w-[36%]'} />
                    <col className={isMultiItem ? 'w-[38%]' : 'w-[38%]'} />
                    <col className={isMultiItem ? 'w-[28%]' : 'w-[26%]'} />
                  </colgroup>
                  <thead className="sticky top-0 z-20 bg-base-100 shadow-[0_1px_0_hsl(var(--bc)/0.1)]">
                    <tr className="text-xs font-medium text-base-content/65">
                      {isMultiItem && (
                        <th className="w-10 text-center">
                          <input
                            type="checkbox"
                            className="checkbox checkbox-xs"
                            checked={allVisibleSelected}
                            onChange={() =>
                              allVisibleSelected ? selectNone() : selectAllVisible()
                            }
                            aria-label={t('selection.all')}
                          />
                        </th>
                      )}
                      <th>{t('import_as_column')}</th>
                      <th>{t('columns.destination')}</th>
                      <th>{t('columns.decision')}</th>
                    </tr>
                  </thead>
                  <tbody>
                    {firstVirtualRow && (
                      <tr aria-hidden="true">
                        <td
                          colSpan={isMultiItem ? 4 : 3}
                          className="p-0"
                          style={{ height: firstVirtualRow.start }}
                        />
                      </tr>
                    )}
                    {virtualRows.map((virtualRow) => {
                      const item = visibleItems[virtualRow.index];
                      return (
                        <ImportBatchWizardItemRow
                          key={item.id}
                          batch={batch}
                          item={item}
                          objects={objects}
                          objectById={objectById}
                          itemById={itemById}
                          schema={schema}
                          busy={bulkBusy || busyItemId === item.id}
                          selected={selected.has(item.id)}
                          showSelection={isMultiItem}
                          frameworkKind={frameworkKindsByItemId?.[item.id] ?? null}
                          virtualIndex={virtualRow.index}
                          measureElement={rowVirtualizer.measureElement}
                          onToggleSelected={toggleSelected}
                          onChooseDestination={onChooseDestination}
                          onChooseManualTarget={onChooseManualTarget}
                          onClassify={onClassify}
                          onSkip={onSkip}
                          onRename={onRename}
                          onRetry={onRetry}
                          onRevealSource={onOpenInExplorer}
                          onRevealDestination={onOpenDestination}
                          onLoadSourcePreview={onLoadSourcePreview}
                        />
                      );
                    })}
                    {bottomSpacer > 0 && (
                      <tr aria-hidden="true">
                        <td
                          colSpan={isMultiItem ? 4 : 3}
                          className="p-0"
                          style={{ height: bottomSpacer }}
                        />
                      </tr>
                    )}
                    {visibleItems.length === 0 && (
                      <tr>
                        <td
                          colSpan={isMultiItem ? 4 : 3}
                          className="py-12 text-center text-sm text-base-content/45"
                        >
                          {t('no_filtered_items')}
                        </td>
                      </tr>
                    )}
                  </tbody>
                </table>
              </div>
            </div>
          </>
        )}

        <ImportBatchWizardFooter
          terminal={terminal}
          processing={processing}
          unresolvedCount={unresolvedItems.length}
          actionableCount={actionableItems.length}
          recoveryCount={recoveryItems.length}
          hasReplacementItems={hasReplacementItems}
          relinkCollections={relinkCollections}
          onRelinkChange={setRelinkCollections}
          onCancel={() => void onCancel()}
          onClose={onClose}
          onCommit={() => void commit()}
        />
      </div>
      <form method="dialog" className="modal-backdrop">
        <button
          type="button"
          tabIndex={-1}
          aria-hidden="true"
          onClick={() => {
            if (!processing) onClose();
          }}
        >
          {t('common:actions.close')}
        </button>
      </form>
    </dialog>
  );
}
