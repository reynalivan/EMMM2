import { useEffect, useState, type RefCallback } from 'react';
import { Check, ExternalLink, Eye, FileArchive, Folder, Pencil, RefreshCw, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type {
  DestinationSuggestion,
  DestinationMatchMethod,
  GameSchema,
  ImportBatch,
  ImportDecision,
  ImportItem,
  ImportSourcePreview,
  JsonValue,
  ReviewReasonCode,
  StableCategory,
} from '../../../shared/api/tauri/bindings.gen';
import type { ObjectSummary } from '@/entities/game-object';
import { archiveErrorKindFromStoredMessage } from '../../../shared/lib/appError';
import { formatWindowsPath } from '@/shared/lib/windowsPath';
import { destinationDecision } from '../utils/importBatchDecision';
import { ImportBatchWizardDestinationPanel } from './ImportBatchWizardDestinationPanel';
import { ImportSourcePreviewCard } from './ImportSourcePreviewCard';
import { MatchScoreBadge } from './MatchScoreBadge';

type Props = {
  batch: ImportBatch;
  item: ImportItem;
  objects: ObjectSummary[];
  schema: GameSchema | null;
  busy: boolean;
  selected: boolean;
  onToggleSelected: () => void;
  onChooseDestination: (
    item: ImportItem,
    suggestion: DestinationSuggestion,
    decision: ImportDecision,
  ) => Promise<void>;
  onChooseManualTarget: (
    item: ImportItem,
    objectId: string,
    decision?: ImportDecision,
  ) => Promise<void>;
  onClassify: (
    item: ImportItem,
    category: StableCategory,
    subCategory: string | null,
    metadata: JsonValue,
  ) => Promise<void>;
  onSkip: (item: ImportItem) => Promise<void>;
  onRename: (item: ImportItem, plannedName: string) => Promise<void>;
  onRetry: (item: ImportItem) => Promise<void>;
  onRevealSource: (item: ImportItem) => Promise<void>;
  onRevealDestination?: (item: ImportItem) => Promise<void>;
  onLoadSourcePreview?: (item: ImportItem) => Promise<ImportSourcePreview>;
  virtualIndex?: number;
  measureElement?: RefCallback<HTMLTableRowElement>;
};

export function ImportBatchWizardItemRow({
  batch,
  busy,
  item,
  objects,
  schema,
  onClassify,
  onChooseDestination,
  onChooseManualTarget,
  onLoadSourcePreview,
  onRename,
  onRetry,
  onRevealDestination,
  onRevealSource,
  onSkip,
  onToggleSelected,
  selected,
  virtualIndex,
  measureElement,
}: Props) {
  const { t } = useTranslation('match_wizard');
  const sourceDisplayName = withoutDisabledPrefix(item.plannedName);
  const suggestedCategory = item.categorySuggestions[0]?.category;
  const fallbackCategory = item.matchCategory ?? 'Other';
  const [plannedName, setPlannedName] = useState(sourceDisplayName);
  const [editing, setEditing] = useState(false);
  const [destinationRequestToken, setDestinationRequestToken] = useState(0);
  const [selectedCategory, setSelectedCategory] = useState<StableCategory>(
    suggestedCategory ?? fallbackCategory,
  );
  useEffect(() => setPlannedName(withoutDisabledPrefix(item.plannedName)), [item.plannedName]);
  useEffect(
    () => setSelectedCategory(suggestedCategory ?? fallbackCategory),
    [fallbackCategory, item.id, suggestedCategory],
  );
  const archiveSource = ['archive_root', 'browser_download'].includes(item.sourceKind);
  const needsRecovery = [
    'committing',
    'reconciling',
    'finalizing_metadata',
    'partial',
    'metadata_pending',
  ].includes(item.status);
  const proceed = !['pending', 'skip'].includes(item.decision) || item.status === 'ready';
  const canEdit = [
    'discovered',
    'staged',
    'awaiting_category',
    'awaiting_destination',
    'ready',
    'skipped',
    'failed',
  ].includes(item.status);
  const canRetry = [
    'discovered',
    'staged',
    'awaiting_destination',
    'failed',
    'partial',
    'metadata_pending',
    'finalizing_metadata',
    'reconciling',
    'committing',
  ].includes(item.status);
  const topSuggestion = item.destinationSuggestions[0] ?? null;
  const categorySuggestion =
    item.categorySuggestions.find((suggestion) => suggestion.category === selectedCategory) ?? null;
  const categoryOptions = categoryOptionsFor(schema);
  const targetComparison = item.targetComparison;
  const canKeepSeparate =
    targetComparison !== null &&
    (targetComparison.outcome === 'target_has_additional_files' ||
      targetComparison.outcome === 'same_name_different_content') &&
    targetComparison.suggestedSeparateName !== null &&
    (topSuggestion !== null || item.destinationObjectId !== null);
  const archiveError = archiveErrorKindFromStoredMessage(item.error);
  const errorText = needsRecovery
    ? t('errors.metadata_pending')
    : item.error
      ? archiveError
        ? t(`errors.archive.${archiveError}`)
        : item.error
      : null;
  const selectedSuggestion = item.destinationSuggestions.find(
    (suggestion) =>
      (item.destinationObjectId !== null && suggestion.objectId === item.destinationObjectId) ||
      (item.destinationPath !== null && suggestion.targetPath === item.destinationPath),
  );
  const hasSelectedDestination =
    item.decision !== 'skip' &&
    (item.destinationObjectId !== null || item.destinationPath !== null);
  const hasManualDestination = hasSelectedDestination && selectedSuggestion === undefined;
  const displayedSuggestion =
    selectedSuggestion ?? (hasSelectedDestination ? undefined : topSuggestion);
  const displayedConfidence =
    displayedSuggestion?.confidencePercentage ??
    (hasManualDestination ? 0 : item.confidencePercentage);
  const displayedTier =
    displayedSuggestion?.confidenceTier ??
    (hasManualDestination ? 'no_match' : item.confidenceTier);
  const displayedMethod = effectiveMatchMethod(displayedSuggestion);
  const selectedObjectName = item.destinationObjectId
    ? objects.find((object) => object.id === item.destinationObjectId)?.name
    : undefined;
  const duplicateSourceName = item.duplicateOfItemId
    ? batch.items.find((candidate) => candidate.id === item.duplicateOfItemId)?.plannedName
    : null;
  const selectedDestinationName =
    selectedObjectName ??
    displayedSuggestion?.folderName ??
    item.destinationPath ??
    t('no_destination');
  const reviewDetails = uniqueMessages([
    errorText,
    targetComparison
      ? t(`target_comparison.${targetComparison.outcome}`, {
          additional: targetComparison.additionalFiles,
          changed: targetComparison.changedFiles,
          missing: targetComparison.missingFiles,
        })
      : null,
    ...item.reviewGate.reasons
      .filter((reason) => !targetComparison || !isTargetComparisonReason(reason.code))
      .map((reason) => t(`review_reasons.${reason.code}`)),
    ...item.diagnostics.map((diagnostic) =>
      t(`diagnostics.${diagnostic.code}`, { defaultValue: diagnostic.recovery }),
    ),
  ]);
  const reviewNeedsAction =
    item.decision === 'pending' || item.status === 'failed' || needsRecovery;

  const saveName = async () => {
    const next = plannedName.trim();
    if (!next || next === sourceDisplayName) {
      setPlannedName(sourceDisplayName);
      setEditing(false);
      return;
    }
    await onRename(item, next);
    setEditing(false);
  };

  return (
    <tr
      ref={measureElement}
      data-index={virtualIndex}
      className={selected ? 'bg-primary/5' : undefined}
    >
      <td className="w-10 text-center align-middle">
        <input
          type="checkbox"
          className="checkbox checkbox-sm checkbox-primary"
          checked={selected}
          onChange={onToggleSelected}
          aria-label={t('selection.item', { name: item.plannedName })}
        />
      </td>
      <td className="min-w-0 align-middle">
        <ImportSourcePreviewCard item={item} loadPreview={onLoadSourcePreview}>
          <div className="group/source flex min-h-14 min-w-0 flex-col justify-center">
            {editing ? (
              <div className="min-w-0">
                <div className="flex items-center gap-1">
                  <input
                    className="input input-sm input-bordered min-w-0 flex-1 font-semibold"
                    value={plannedName}
                    onChange={(event) => setPlannedName(event.target.value)}
                    onKeyDown={(event) => {
                      if (event.key === 'Enter') void saveName();
                      if (event.key === 'Escape') {
                        setPlannedName(sourceDisplayName);
                        setEditing(false);
                      }
                    }}
                    disabled={busy}
                    autoFocus
                  />
                  <button
                    type="button"
                    className="btn btn-ghost btn-square btn-sm text-success"
                    onClick={() => void saveName()}
                    aria-label={t('actions.save_name')}
                  >
                    <Check size={15} />
                  </button>
                  <button
                    type="button"
                    className="btn btn-ghost btn-square btn-sm text-error"
                    onClick={() => {
                      setPlannedName(sourceDisplayName);
                      setEditing(false);
                    }}
                    aria-label={t('common:actions.cancel')}
                  >
                    <X size={15} />
                  </button>
                </div>
                <p
                  className="mt-1 truncate text-[11px] text-base-content/55"
                  title={t('source.source_unchanged')}
                >
                  {t('source.destination_preview', {
                    destination: selectedDestinationName,
                    name: plannedName.trim() || sourceDisplayName,
                  })}
                </p>
              </div>
            ) : (
              <div className="flex min-w-0 items-center gap-1">
                <span className="truncate font-semibold">{sourceDisplayName}</span>
                <button
                  type="button"
                  className="btn btn-ghost btn-square btn-xs opacity-0 transition-opacity group-hover/source:opacity-100 focus:opacity-100"
                  disabled={!canEdit || busy}
                  onClick={() => setEditing(true)}
                  aria-label={t('source.edit_name')}
                  title={t('source.edit_name')}
                >
                  <Pencil size={13} />
                </button>
              </div>
            )}
            {!editing && (
              <div className="mt-0.5 flex min-w-0 items-center gap-1.5 text-[11px] leading-4 text-base-content/50">
                {archiveSource ? (
                  <FileArchive size={13} className="shrink-0" aria-hidden="true" />
                ) : (
                  <Folder size={13} className="shrink-0" aria-hidden="true" />
                )}
                <button
                  type="button"
                  className="truncate text-left hover:text-primary hover:underline"
                  title={formatWindowsPath(item.sourcePath)}
                  onClick={() => void onRevealSource(item)}
                >
                  {shortPath(item.sourcePath)}
                </button>
                <ExternalLink
                  size={11}
                  className="shrink-0 opacity-0 group-hover/source:opacity-60"
                  aria-hidden="true"
                />
              </div>
            )}
            <div className="mt-1 flex flex-wrap items-center gap-1">
              <span className="badge badge-ghost badge-xs">
                {t(`content_kind.${item.contentKind}`)}
              </span>
              <span className="badge badge-ghost badge-xs">
                {t(`package_shape.${item.packageShape}`)}
              </span>
              {duplicateSourceName && (
                <span
                  className="badge badge-warning badge-xs"
                  title={t('source.duplicate_of', { name: duplicateSourceName })}
                >
                  {t('review.duplicate')}
                </span>
              )}
            </div>
            {item.status === 'awaiting_category' && (
              <div className="mt-2 flex flex-wrap items-end gap-2 rounded-lg border border-warning/30 bg-warning/5 p-2">
                <label className="min-w-32 flex-1 text-xs text-base-content/70">
                  {t('classification_object_type')}
                  <select
                    aria-label={t('classification_object_type')}
                    className="select select-bordered select-xs mt-1 w-full"
                    disabled={busy}
                    value={selectedCategory}
                    onChange={(event) => setSelectedCategory(event.target.value as StableCategory)}
                  >
                    {categoryOptions.map((category) => (
                      <option key={category} value={category}>
                        {t(`categories.${category}`, { defaultValue: category })}
                      </option>
                    ))}
                  </select>
                </label>
                <button
                  type="button"
                  className="btn btn-primary btn-xs"
                  disabled={busy}
                  onClick={() =>
                    void onClassify(
                      item,
                      selectedCategory,
                      categorySuggestion?.subCategory ?? null,
                      categorySuggestion?.metadata ?? {},
                    )
                  }
                >
                  {t('actions.confirm')}
                </button>
              </div>
            )}
          </div>
        </ImportSourcePreviewCard>
        {reviewNeedsAction && reviewDetails.length > 0 && (
          <details className="mt-2 text-xs">
            <summary className="cursor-pointer text-warning marker:text-warning">
              <span className={`badge badge-xs ${errorText ? 'badge-error' : 'badge-warning'}`}>
                {t(errorText ? 'review.fix_source' : 'review.required')}
              </span>
              <span className="ml-1 text-base-content/60">
                {t('review.details', { count: reviewDetails.length })}
              </span>
            </summary>
            <ul className="mt-2 space-y-1 border-l border-warning/30 pl-3 leading-snug text-base-content/70">
              {reviewDetails.map((detail) => (
                <li key={detail}>{detail}</li>
              ))}
            </ul>
          </details>
        )}
      </td>
      <td className="min-w-0 align-middle">
        <div className="flex min-h-14 min-w-0 items-center gap-1.5">
          <div className="min-w-0 flex-1">
            <ImportBatchWizardDestinationPanel
              batch={batch}
              busy={busy}
              item={item}
              objects={objects}
              openRequestToken={destinationRequestToken}
              onChooseDestination={onChooseDestination}
              onChooseManualTarget={onChooseManualTarget}
            />
          </div>
          {item.destinationPath && onRevealDestination && (
            <button
              type="button"
              className="btn btn-ghost btn-square h-11 min-h-11 w-11 shrink-0"
              onClick={() => void onRevealDestination(item)}
              aria-label={t('actions.view_destination')}
              title={t('actions.view_destination')}
            >
              <Eye size={16} />
            </button>
          )}
        </div>
      </td>
      <td className="min-w-0 align-middle">
        <MatchScoreBadge
          score={displayedConfidence}
          tier={displayedTier}
          destinationName={selectedDestinationName}
          method={displayedMethod}
          manual={hasManualDestination}
          categoryWarning={
            selectedSuggestion?.warning !== null && selectedSuggestion?.warning !== undefined
          }
        />
      </td>
      <td className="w-48 min-w-0 align-middle">
        <div className="flex min-h-14 w-full min-w-0 flex-col justify-center gap-px">
          <button
            type="button"
            className={`btn btn-xs h-auto min-h-6 w-full min-w-0 justify-start whitespace-normal break-words text-left leading-tight ${proceed ? 'btn-success' : 'btn-ghost'}`}
            disabled={busy}
            onClick={() => {
              if (!proceed && topSuggestion) {
                void onChooseDestination(
                  item,
                  topSuggestion,
                  destinationDecision(batch, topSuggestion),
                );
              } else if (!proceed) {
                setDestinationRequestToken((current) => current + 1);
              }
            }}
          >
            <span className="min-w-0 break-words whitespace-normal text-left leading-tight">
              {t('actions.proceed')}
            </span>
          </button>
          {canKeepSeparate && targetComparison && (
            <button
              type="button"
              className="btn btn-xs h-auto min-h-6 w-full min-w-0 justify-start whitespace-normal break-words text-left leading-tight"
              disabled={busy}
              onClick={() => {
                if (topSuggestion) {
                  void onChooseDestination(item, topSuggestion, 'keep_separate');
                } else if (item.destinationObjectId) {
                  void onChooseManualTarget(item, item.destinationObjectId, 'keep_separate');
                }
              }}
              title={targetComparison.suggestedSeparateName ?? undefined}
            >
              <span className="min-w-0 break-words whitespace-normal text-left leading-tight">
                {t('actions.keep_separate', { name: targetComparison.suggestedSeparateName })}
              </span>
            </button>
          )}
          <button
            type="button"
            className={`btn btn-xs h-auto min-h-6 w-full min-w-0 justify-start whitespace-normal break-words text-left leading-tight ${
              item.decision === 'skip' ? 'btn-warning' : 'btn-ghost'
            }`}
            disabled={busy}
            onClick={() => void onSkip(item)}
          >
            <span className="min-w-0 break-words whitespace-normal text-left leading-tight">
              {t('actions.skip')}
            </span>
          </button>
        </div>
        {canRetry && (
          <button
            type="button"
            className="btn btn-ghost btn-xs mt-1 gap-1"
            disabled={busy}
            onClick={() => void onRetry(item)}
          >
            <RefreshCw size={11} /> {needsRecovery ? t('actions.resume') : t('actions.retry')}
          </button>
        )}
      </td>
    </tr>
  );
}

function shortPath(path: string): string {
  const parts = formatWindowsPath(path).split('\\').filter(Boolean);
  if (parts.length <= 2) return parts.join('\\');
  return `…\\${parts.slice(-2).join('\\')}`;
}

function withoutDisabledPrefix(name: string): string {
  return name.replace(/^disable(?:d)?[\s_-]+/i, '').trim() || name;
}

function isTargetComparisonReason(code: ReviewReasonCode): boolean {
  return (
    code === 'target_has_additional_files' ||
    code === 'target_name_conflict' ||
    code === 'target_comparison_incomplete'
  );
}

const CATEGORY_OPTIONS: StableCategory[] = ['Character', 'Weapon', 'UI', 'Other'];

function categoryOptionsFor(schema: GameSchema | null): StableCategory[] {
  const fromSchema = (schema?.categories ?? [])
    .map((category) => category.name)
    .filter((category): category is StableCategory =>
      CATEGORY_OPTIONS.includes(category as StableCategory),
    );
  return [...new Set([...fromSchema, ...CATEGORY_OPTIONS])];
}

function uniqueMessages(messages: Array<string | null>): string[] {
  return [...new Set(messages.filter((message): message is string => Boolean(message)))];
}

function effectiveMatchMethod(
  suggestion: DestinationSuggestion | undefined,
): DestinationMatchMethod {
  if (!suggestion) return 'no_name_match';
  if (
    suggestion.matchMethod === 'no_name_match' &&
    (suggestion.kind === 'create_canonical' ||
      (suggestion.canonicalEntryKey !== null && suggestion.confidencePercentage >= 75))
  ) {
    return 'canonical_identity';
  }
  return suggestion.matchMethod ?? 'no_name_match';
}
