import { memo, useEffect, useState, type RefCallback } from 'react';
import { createPortal } from 'react-dom';
import {
  AlertTriangle,
  Check,
  ExternalLink,
  Eye,
  FileArchive,
  Folder,
  MoreHorizontal,
  Pencil,
  RefreshCw,
  X,
} from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type {
  BundleFolderKind,
  DestinationSuggestion,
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
import { stripDisabledPrefix, stripTypedDisabledPrefix } from '@/shared/lib/disabledPrefix';
import { formatWindowsPath } from '@/shared/lib/windowsPath';
import { needsMetadataRecovery } from '../importBatchWizardModel';
import { destinationDecision } from '../utils/importBatchDecision';
import {
  effectiveMatchMethod,
  resolveDisplayedDestination,
  STABLE_CATEGORIES,
} from '../utils/importBatchDisplay';
import { ImportBatchWizardDestinationPanel } from './ImportBatchWizardDestinationPanel';
import { ImportSourcePreviewCard } from './ImportSourcePreviewCard';
import { MatchScoreBadge } from './MatchScoreBadge';
import { useFloatingPopoverPosition } from './useFloatingPopoverPosition';

type Props = {
  batch: ImportBatch;
  item: ImportItem;
  objects: ObjectSummary[];
  objectById?: Map<string, ObjectSummary>;
  itemById?: Map<string, ImportItem>;
  schema: GameSchema | null;
  busy: boolean;
  selected: boolean;
  showSelection?: boolean;
  frameworkKind?: BundleFolderKind | null;
  onToggleSelected: (itemId: string) => void;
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
  onClassify: (
    item: ImportItem,
    category: StableCategory,
    subCategory: string | null,
    metadata: JsonValue,
  ) => Promise<boolean | void>;
  onSkip: (item: ImportItem) => Promise<boolean | void>;
  onRename: (item: ImportItem, plannedName: string) => Promise<boolean | void>;
  onRetry: (item: ImportItem) => Promise<boolean | void>;
  onRevealSource: (item: ImportItem) => Promise<void>;
  onRevealDestination?: (item: ImportItem) => Promise<void>;
  onLoadSourcePreview?: (item: ImportItem) => Promise<ImportSourcePreview>;
  virtualIndex?: number;
  measureElement?: RefCallback<HTMLTableRowElement>;
};

export const ImportBatchWizardItemRow = memo(function ImportBatchWizardItemRow({
  batch,
  busy,
  item,
  objects,
  objectById,
  itemById,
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
  showSelection = true,
  frameworkKind = null,
  virtualIndex,
  measureElement,
}: Props) {
  const { t } = useTranslation('match_wizard');
  const sourceDisplayName = withoutDisabledPrefix(item.plannedName);
  const suggestedCategory = item.categorySuggestions[0]?.category;
  const fallbackCategory = item.matchCategory ?? 'Other';
  const [plannedName, setPlannedName] = useState(sourceDisplayName);
  const [editing, setEditing] = useState(false);
  const [actionsMenuOpen, setActionsMenuOpen] = useState(false);
  const [showAllDetails, setShowAllDetails] = useState(false);
  const [destinationRequestToken, setDestinationRequestToken] = useState(0);
  const {
    triggerRef: menuTriggerRef,
    popoverRef: menuPopoverRef,
    popoverPosition: menuPosition,
    portalContainer: menuPortalContainer,
  } = useFloatingPopoverPosition<HTMLButtonElement>({
    open: actionsMenuOpen,
    minWidth: 192,
    maxWidth: 224,
    maxHeight: 220,
    minHeight: 80,
    flipThreshold: 180,
  });
  useEffect(() => {
    if (!actionsMenuOpen) return;
    const closeOutside = (event: MouseEvent) => {
      const target = event.target as Node;
      if (!menuTriggerRef.current?.contains(target) && !menuPopoverRef.current?.contains(target)) {
        setActionsMenuOpen(false);
      }
    };
    const closeOnEscape = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault();
        setActionsMenuOpen(false);
        menuTriggerRef.current?.focus();
      }
    };
    document.addEventListener('mousedown', closeOutside);
    document.addEventListener('keydown', closeOnEscape);
    return () => {
      document.removeEventListener('mousedown', closeOutside);
      document.removeEventListener('keydown', closeOnEscape);
    };
  }, [actionsMenuOpen, menuPopoverRef, menuTriggerRef]);
  const [selectedCategory, setSelectedCategory] = useState<StableCategory>(
    suggestedCategory ?? fallbackCategory,
  );
  useEffect(() => setPlannedName(withoutDisabledPrefix(item.plannedName)), [item.plannedName]);
  useEffect(
    () => setSelectedCategory(suggestedCategory ?? fallbackCategory),
    [fallbackCategory, item.id, suggestedCategory],
  );
  const archiveSource = ['archive_root', 'browser_download'].includes(item.sourceKind);
  const needsRecovery = needsMetadataRecovery(item);
  const canDecideDestination = ['awaiting_destination', 'ready', 'skipped'].includes(item.status);
  const canSkip = canDecideDestination || item.status === 'failed';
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
  const categorySuggestion =
    item.categorySuggestions.find((suggestion) => suggestion.category === selectedCategory) ?? null;
  const categoryOptions = categoryOptionsFor(schema);
  const {
    proposed: topSuggestion,
    selectedSuggestion,
    hasManualDestination,
    displayedSuggestion,
  } = resolveDisplayedDestination(item);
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
  const displayedConfidence =
    displayedSuggestion?.confidencePercentage ??
    (hasManualDestination ? 0 : item.confidencePercentage);
  const displayedTier =
    displayedSuggestion?.confidenceTier ??
    (hasManualDestination ? 'no_match' : item.confidenceTier);
  const displayedMethod = effectiveMatchMethod(displayedSuggestion ?? undefined);
  const selectedObjectName = item.destinationObjectId
    ? (objectById?.get(item.destinationObjectId)?.name ??
      objects.find((object) => object.id === item.destinationObjectId)?.name)
    : undefined;
  const duplicateSourceName = item.duplicateOfItemId
    ? (itemById?.get(item.duplicateOfItemId)?.plannedName ??
      batch.items.find((candidate) => candidate.id === item.duplicateOfItemId)?.plannedName)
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
      .filter(
        (reason) =>
          reason.code !== 'identity_needs_confirmation' && reason.code !== 'identity_no_match',
      )
      .map((reason) => t(`review_reasons.${reason.code}`)),
    ...item.diagnostics.map((diagnostic) =>
      t(`diagnostics.${diagnostic.code}`, { defaultValue: diagnostic.recovery }),
    ),
  ]);
  const reviewNeedsAction =
    item.decision === 'pending' || item.status === 'failed' || needsRecovery;

  const sourceFileName = fileNameOnly(item.sourcePath);
  const showSourceFileName = archiveSource || sourceFileName !== sourceDisplayName;
  const showSpecialContentKind = ['patch', 'utility', 'foreign_game'].includes(item.contentKind);
  const showSpecialPackageShape = ['composite', 'bundle'].includes(item.packageShape);
  const showInlineRetry = item.status === 'failed' || needsRecovery;
  const hasExceptionBadges =
    showSpecialContentKind ||
    showSpecialPackageShape ||
    frameworkKind === 'shared_framework' ||
    frameworkKind === 'framework_candidate' ||
    Boolean(duplicateSourceName);

  const saveName = async () => {
    const next = plannedName.trim();
    if (!next || next === sourceDisplayName) {
      setPlannedName(sourceDisplayName);
      setEditing(false);
      return;
    }
    const result = await onRename(item, next);
    if (result !== false) setEditing(false);
  };

  return (
    <tr
      ref={measureElement}
      data-index={virtualIndex}
      className={selected && showSelection ? 'bg-primary/5' : undefined}
    >
      {showSelection && (
        <td className="w-10 text-center align-middle">
          <input
            type="checkbox"
            className="checkbox checkbox-sm checkbox-primary"
            checked={selected}
            onChange={() => onToggleSelected(item.id)}
            aria-label={t('selection.item', { name: item.plannedName })}
          />
        </td>
      )}
      <td className="min-w-0 align-middle">
        <div className="group/source flex min-h-14 min-w-0 flex-col justify-center">
          <ImportSourcePreviewCard item={item} disabled={editing} loadPreview={onLoadSourcePreview}>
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
                    disabled={busy}
                    onClick={() => void saveName()}
                    aria-label={t('actions.save_name')}
                  >
                    <Check size={15} />
                  </button>
                  <button
                    type="button"
                    className="btn btn-ghost btn-square btn-sm text-error"
                    disabled={busy}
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
              <>
                <div className="flex min-w-0 items-center gap-1">
                  <span className="truncate font-semibold">{sourceDisplayName}</span>
                  <button
                    type="button"
                    className="btn btn-ghost btn-square btn-xs opacity-50 transition-opacity hover:opacity-100 focus:opacity-100"
                    disabled={!canEdit || busy}
                    onClick={() => setEditing(true)}
                    aria-label={t('source.edit_name')}
                    title={t('source.edit_name')}
                  >
                    <Pencil size={13} />
                  </button>
                </div>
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
                    {showSourceFileName ? sourceFileName : t('source.open_folder')}
                  </button>
                  <ExternalLink
                    size={11}
                    className="shrink-0 opacity-45 group-hover/source:opacity-80"
                    aria-hidden="true"
                  />
                </div>
              </>
            )}
          </ImportSourcePreviewCard>
          {hasExceptionBadges && (
            <div className="mt-1.5 flex flex-wrap items-center gap-1">
              {showSpecialContentKind && (
                <span className="badge badge-ghost badge-xs">
                  {t(`content_kind.${item.contentKind}`)}
                </span>
              )}
              {showSpecialPackageShape && (
                <span className="badge badge-ghost badge-xs">
                  {t(`package_shape.${item.packageShape}`)}
                </span>
              )}
              {frameworkKind === 'shared_framework' && (
                <span className="badge badge-info badge-xs" title={t('framework.shared_hint')}>
                  {t('framework.shared')}
                </span>
              )}
              {frameworkKind === 'framework_candidate' && (
                <span
                  className="badge badge-info badge-outline badge-xs"
                  title={t('framework.candidate_hint')}
                >
                  {t('framework.candidate')}
                </span>
              )}
              {duplicateSourceName && (
                <span
                  className="badge badge-warning badge-xs"
                  title={t('source.duplicate_of', { name: duplicateSourceName })}
                >
                  {t('review.duplicate')}
                </span>
              )}
            </div>
          )}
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
        {reviewNeedsAction && reviewDetails.length > 0 && (
          <div className="mt-1.5 text-[11px] leading-snug">
            <p className={`flex items-start gap-1.5 ${errorText ? 'text-error' : 'text-warning'}`}>
              <AlertTriangle size={12} className="mt-0.5 shrink-0" aria-hidden="true" />
              <span className="min-w-0 flex-1 text-base-content/75">
                {reviewDetails[0]}
                {reviewDetails.length > 1 && (
                  <button
                    type="button"
                    className="ml-1.5 font-medium text-primary hover:underline"
                    onClick={() => setShowAllDetails((open) => !open)}
                  >
                    {showAllDetails
                      ? t('review.less')
                      : t('review.more', { count: reviewDetails.length - 1 })}
                  </button>
                )}
              </span>
            </p>
            {showAllDetails && reviewDetails.length > 1 && (
              <ul className="mt-1 space-y-0.5 pl-4 text-base-content/65">
                {reviewDetails.slice(1).map((detail) => (
                  <li key={detail}>{detail}</li>
                ))}
              </ul>
            )}
          </div>
        )}
      </td>
      <td className="min-w-0 align-middle">
        <div className="flex min-h-14 min-w-0 flex-col justify-center">
          <ImportBatchWizardDestinationPanel
            batch={batch}
            busy={busy}
            item={item}
            objects={objects}
            objectById={objectById}
            openRequestToken={destinationRequestToken}
            onChooseDestination={onChooseDestination}
            onChooseManualTarget={onChooseManualTarget}
          />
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
        </div>
      </td>
      <td className="min-w-0 align-middle">
        <div className="flex min-h-14 w-full min-w-0 flex-col justify-center gap-1.5">
          <div className="flex items-center justify-end gap-1.5">
            <div className="join shrink-0">
              <button
                type="button"
                className={`btn btn-sm join-item h-8 px-3 ${
                  proceed
                    ? 'btn-success'
                    : 'btn-outline border-base-300 bg-base-100 text-base-content/80 hover:bg-base-200'
                }`}
                aria-pressed={proceed}
                disabled={busy || !canDecideDestination}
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
                {t('actions.proceed')}
              </button>
              <button
                type="button"
                className={`btn btn-sm join-item h-8 px-3 ${
                  item.decision === 'skip'
                    ? 'btn-warning'
                    : 'btn-outline border-base-300 bg-base-100 text-base-content/80 hover:bg-base-200'
                }`}
                aria-pressed={item.decision === 'skip'}
                disabled={busy || !canSkip}
                onClick={() => void onSkip(item)}
              >
                {t('actions.skip')}
              </button>
            </div>
            <div className="shrink-0">
              <button
                ref={menuTriggerRef}
                type="button"
                className="btn btn-ghost btn-square btn-sm h-8 w-8 text-base-content/60 hover:text-base-content"
                aria-label={t('actions.more')}
                aria-expanded={actionsMenuOpen}
                aria-haspopup="menu"
                disabled={busy}
                onClick={() => setActionsMenuOpen((open) => !open)}
              >
                <MoreHorizontal size={16} aria-hidden="true" />
              </button>
              {actionsMenuOpen &&
                menuPosition &&
                createPortal(
                  <div
                    ref={menuPopoverRef}
                    role="menu"
                    className="fixed z-[calc(var(--workspace-layer-modal)+1)] overflow-y-auto rounded-box border border-base-300 bg-base-100 p-1.5 text-xs shadow-lg"
                    style={{
                      left: menuPosition.left,
                      ...(menuPosition.openAbove
                        ? { bottom: menuPosition.bottom }
                        : { top: menuPosition.top }),
                      width: menuPosition.width,
                      maxHeight: menuPosition.maxHeight,
                    }}
                  >
                    <ul className="menu p-0">
                      {canRetry && !showInlineRetry && (
                        <li>
                          <button
                            type="button"
                            role="menuitem"
                            onClick={() => {
                              setActionsMenuOpen(false);
                              void onRetry(item);
                            }}
                          >
                            <RefreshCw size={13} aria-hidden="true" />
                            {needsRecovery ? t('actions.resume') : t('actions.retry')}
                          </button>
                        </li>
                      )}
                      {canEdit && (
                        <li>
                          <button
                            type="button"
                            role="menuitem"
                            onClick={() => {
                              setActionsMenuOpen(false);
                              setEditing(true);
                            }}
                          >
                            <Pencil size={13} aria-hidden="true" />
                            {t('actions.rename')}
                          </button>
                        </li>
                      )}
                      <li>
                        <button
                          type="button"
                          role="menuitem"
                          onClick={() => {
                            setActionsMenuOpen(false);
                            void onRevealSource(item);
                          }}
                        >
                          <ExternalLink size={13} aria-hidden="true" />
                          {t('actions.open')}
                        </button>
                      </li>
                      {item.destinationPath && onRevealDestination && (
                        <li>
                          <button
                            type="button"
                            role="menuitem"
                            onClick={() => {
                              setActionsMenuOpen(false);
                              void onRevealDestination(item);
                            }}
                          >
                            <Eye size={13} aria-hidden="true" />
                            {t('actions.view_destination')}
                          </button>
                        </li>
                      )}
                    </ul>
                  </div>,
                  menuPortalContainer ?? document.body,
                )}
            </div>
          </div>
          {canKeepSeparate && targetComparison && (
            <button
              type="button"
              className="btn btn-xs h-auto min-h-6 w-full justify-center whitespace-normal break-words text-center leading-tight"
              disabled={busy || !canDecideDestination}
              onClick={() => {
                if (topSuggestion) {
                  void onChooseDestination(item, topSuggestion, 'keep_separate');
                } else if (item.destinationObjectId) {
                  void onChooseManualTarget(item, item.destinationObjectId, 'keep_separate');
                }
              }}
              title={targetComparison.suggestedSeparateName ?? undefined}
            >
              {t('actions.keep_separate', { name: targetComparison.suggestedSeparateName })}
            </button>
          )}
          {showInlineRetry && (
            <button
              type="button"
              className="btn btn-ghost btn-xs self-end gap-1"
              disabled={busy}
              onClick={() => void onRetry(item)}
            >
              <RefreshCw size={11} aria-hidden="true" />
              {needsRecovery ? t('actions.resume') : t('actions.retry')}
            </button>
          )}
        </div>
      </td>
    </tr>
  );
});

function fileNameOnly(path: string): string {
  const normalized = path.replace(/[\\/]+$/, '');
  const parts = normalized.split(/[\\/]/);
  return parts[parts.length - 1] || path;
}

function withoutDisabledPrefix(name: string): string {
  return stripDisabledPrefix(stripTypedDisabledPrefix(name)) || name;
}

function isTargetComparisonReason(code: ReviewReasonCode): boolean {
  return (
    code === 'target_has_additional_files' ||
    code === 'target_name_conflict' ||
    code === 'target_comparison_incomplete'
  );
}

function categoryOptionsFor(schema: GameSchema | null): StableCategory[] {
  const fromSchema = (schema?.categories ?? [])
    .map((category) => category.name)
    .filter((category): category is StableCategory =>
      STABLE_CATEGORIES.includes(category as StableCategory),
    );
  return [...new Set([...fromSchema, ...STABLE_CATEGORIES])];
}

function uniqueMessages(messages: Array<string | null>): string[] {
  return [...new Set(messages.filter((message): message is string => Boolean(message)))];
}
