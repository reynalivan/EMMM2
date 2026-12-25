import { useEffect, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { Check, CheckSquare, RefreshCw, Square, X } from 'lucide-react';
import { lockedObjectIds, RANDOMIZER_CATEGORIES } from './randomizerHelpers';
import { RandomizerProposalList } from './RandomizerProposalList';
import { RandomizerReviewSection } from './RandomizerReviewSection';
import { useRandomizerState } from './useRandomizerState';

interface RandomizerModalProps {
  open: boolean;
  onClose: () => void;
  gameId: string;
}

export default function RandomizerModal({ open, onClose, gameId }: RandomizerModalProps) {
  const { t } = useTranslation('collections');
  const dialogRef = useRef<HTMLDialogElement>(null);
  const state = useRandomizerState(open, gameId, onClose);

  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog) return;
    if (open && !dialog.open) dialog.showModal();
    if (!open && dialog.open) dialog.close();
  }, [open]);

  const hasSelections = state.selectedProposals.length > 0;
  const hasResults = state.proposals.length > 0;
  const allSelected =
    state.selectableProposals.length > 0 &&
    state.selectedProposals.length === state.selectableProposals.length;
  const hasScope = state.scope.categories.length > 0 || state.scope.include_unclassified;
  const hasWarnings =
    !!state.preview &&
    (state.preview.unsafe_mod_names.length > 0 || state.preview.runtime_conflicts.length > 0);
  const hasLockedSharedObject = (() => {
    if (state.lockedSlotKeys.size === 0) return false;
    const lockedObjects = new Set(lockedObjectIds(state.lockedSlotKeys));
    const counts = new Map<string, number>();
    for (const proposal of state.proposals) {
      if (lockedObjects.has(proposal.object_id)) {
        counts.set(proposal.object_id, (counts.get(proposal.object_id) ?? 0) + 1);
      }
    }
    return [...counts.values()].some((count) => count > 1);
  })();

  return (
    <dialog
      ref={dialogRef}
      className="modal"
      onCancel={(event) => {
        if (state.applying) event.preventDefault();
      }}
      onClose={() => {
        if (!state.applying) onClose();
      }}
    >
      <div className="modal-box relative flex max-h-[90vh] w-11/12 max-w-2xl flex-col overflow-y-auto border border-base-content/10 bg-base-100 shadow-none">
        <button
          className="btn btn-sm btn-circle btn-ghost absolute right-2 top-2 z-10"
          onClick={onClose}
          disabled={state.applying}
        >
          <X size={16} aria-hidden="true" />
        </button>

        <div className="flex justify-between items-center mb-4 pr-8">
          <h3 className="text-base font-medium">{t('randomizer.title')}</h3>
        </div>

        <p className="text-sm opacity-70 mb-4">{t('randomizer.desc')}</p>

        {state.error && <div className="alert alert-error text-sm py-2 mb-4">{state.error}</div>}
        {state.runtimeStateError && state.hasUnsavedRuntime === null && (
          <div className="alert alert-error text-sm py-2 mb-4 flex items-center justify-between gap-2">
            <span>{state.runtimeStateError}</span>
            <button
              type="button"
              className="btn btn-ghost btn-xs"
              onClick={state.retryRuntimeState}
            >
              {t('common:actions.retry', { defaultValue: 'Retry' })}
            </button>
          </div>
        )}

        <fieldset className="mb-4 rounded-lg border border-base-300 p-3">
          <legend className="px-1 text-sm font-semibold">{t('randomizer.scope_title')}</legend>
          <div className="flex flex-wrap gap-x-4 gap-y-2">
            {RANDOMIZER_CATEGORIES.map((category) => (
              <label key={category.value} className="label cursor-pointer justify-start gap-2 p-0">
                <input
                  type="checkbox"
                  className="checkbox checkbox-sm checkbox-primary"
                  checked={state.scope.categories.includes(category.value)}
                  disabled={state.applying}
                  onChange={() => state.toggleScopeCategory(category.value)}
                />
                <span className="label-text">
                  {t(`randomizer.scope_${category.translationKey}`)}
                </span>
              </label>
            ))}
            <label className="label cursor-pointer justify-start gap-2 p-0">
              <input
                type="checkbox"
                className="checkbox checkbox-sm checkbox-primary"
                checked={state.scope.include_unclassified}
                disabled={state.applying}
                onChange={(event) =>
                  state.setScope((current) => ({
                    ...current,
                    include_unclassified: event.target.checked,
                  }))
                }
              />
              <span className="label-text">{t('randomizer.scope_unclassified')}</span>
            </label>
            <label className="label cursor-pointer justify-start gap-2 p-0">
              <input
                type="checkbox"
                className="checkbox checkbox-sm checkbox-primary"
                checked={state.includeVanillaChance}
                disabled={state.loading || state.applying}
                onChange={(event) => state.setIncludeVanillaChance(event.target.checked)}
              />
              <span className="label-text">{t('randomizer.include_vanilla')}</span>
            </label>
          </div>
          {!hasScope && <p className="mt-2 text-xs text-error">{t('randomizer.scope_required')}</p>}
        </fieldset>

        <div className="flex-1 min-h-75 overflow-y-auto rounded-xl border border-base-300 bg-base-200/50 p-2">
          {state.loading ? (
            <div className="flex flex-col items-center justify-center h-full gap-4 opacity-70">
              <span className="loading loading-spinner loading-lg text-primary"></span>
              <p>{t('randomizer.consulting')}</p>
            </div>
          ) : hasResults ? (
            <div className="space-y-2">
              <div className="flex justify-between items-center px-2 py-1 bg-base-300/30 rounded-lg mb-2">
                <button
                  className="btn btn-xs btn-ghost gap-2"
                  onClick={state.toggleAll}
                  disabled={state.applying || state.selectableProposals.length === 0}
                >
                  {allSelected ? <CheckSquare size={14} /> : <Square size={14} />}
                  {allSelected ? t('randomizer.deselect_all') : t('randomizer.select_all')}
                </button>
                <span className="text-xs opacity-60">
                  {t('randomizer.selection_status', {
                    selected: state.selectedProposals.length,
                    total: state.proposals.length,
                  })}
                </span>
              </div>

              <RandomizerProposalList
                gameId={gameId}
                proposals={state.proposals}
                lockedSlotKeys={state.lockedSlotKeys}
                selectedModIds={state.selectedModIds}
                applying={state.applying}
                reviewing={state.reviewing}
                onToggleSelection={state.toggleSelection}
                onToggleKeepCurrent={state.toggleKeepCurrent}
              />
              {hasLockedSharedObject && (
                <p className="px-2 pt-1 text-xs text-base-content/65">
                  {t('randomizer.keep_current_object_hint', {
                    defaultValue: 'Keeping a skin slot also excludes that object on reroll.',
                  })}
                </p>
              )}
            </div>
          ) : (
            <RandomizerProposalList
              gameId={gameId}
              proposals={state.proposals}
              lockedSlotKeys={state.lockedSlotKeys}
              selectedModIds={state.selectedModIds}
              applying={state.applying}
              reviewing={state.reviewing}
              onToggleSelection={state.toggleSelection}
              onToggleKeepCurrent={state.toggleKeepCurrent}
            />
          )}
        </div>

        {state.hasUnsavedRuntime === true && (
          <div className="mt-4 space-y-2 rounded-lg border border-base-300 p-3">
            <label
              className="label cursor-pointer justify-start gap-3 p-0"
              htmlFor="randomizer-backup-enabled"
            >
              <input
                id="randomizer-backup-enabled"
                type="checkbox"
                className="checkbox checkbox-primary checkbox-sm"
                checked={state.backupEnabled}
                disabled={state.applying}
                onChange={(event) => {
                  state.setBackupEnabled(event.target.checked);
                  state.invalidatePreview();
                }}
              />
              <span className="label-text">{t('randomizer.backup_enabled')}</span>
            </label>
            {state.backupEnabled && (
              <input
                className="input input-sm input-bordered w-full"
                value={state.backupName}
                onChange={(event) => {
                  state.setBackupName(event.target.value);
                  state.invalidatePreview();
                }}
                placeholder={t('randomizer.backup_name_placeholder')}
                disabled={state.applying}
                required
              />
            )}
          </div>
        )}

        {state.preview && (
          <RandomizerReviewSection
            preview={state.preview}
            lockedCount={state.lockedSlotKeys.size}
            hasWarnings={hasWarnings}
            warningsAcknowledged={state.warningsAcknowledged}
            applying={state.applying}
            onToggleAcknowledge={state.setWarningsAcknowledged}
          />
        )}

        <div className="mt-4 flex w-full gap-2 border-t border-base-300 pt-4">
          <button
            className={`btn gap-2 ${hasResults ? 'btn-neutral flex-1' : 'btn-primary mx-auto min-w-40'}`}
            onClick={state.handleRoll}
            disabled={!hasScope || state.loading || state.applying}
          >
            <RefreshCw size={18} className={state.loading ? 'animate-spin' : ''} />
            {hasResults ? t('randomizer.reroll') : t('randomizer.roll')}
          </button>

          {hasResults &&
            (state.preview ? (
              <button
                className="btn btn-primary flex-1 gap-2"
                onClick={state.handleApply}
                disabled={
                  state.applying ||
                  (hasWarnings && !state.warningsAcknowledged) ||
                  state.hasUnsavedRuntime === null ||
                  (state.backupEnabled &&
                    state.hasUnsavedRuntime === true &&
                    !state.backupName.trim())
                }
              >
                {state.applying ? (
                  <span className="loading loading-spinner loading-sm" aria-hidden="true" />
                ) : (
                  <Check size={18} />
                )}
                {state.applying
                  ? t('randomizer.applying')
                  : t('randomizer.confirm_apply', { count: state.selectedProposals.length })}
              </button>
            ) : (
              <button
                className="btn btn-primary flex-1 gap-2"
                onClick={state.handleReview}
                disabled={
                  !hasSelections ||
                  !state.rolledScope ||
                  !state.rolledSafetyFilter ||
                  state.loading ||
                  state.reviewing ||
                  state.hasUnsavedRuntime === null ||
                  (state.backupEnabled &&
                    state.hasUnsavedRuntime === true &&
                    !state.backupName.trim())
                }
              >
                {state.reviewing ? (
                  <span className="loading loading-spinner loading-sm" aria-hidden="true" />
                ) : (
                  <Check size={18} />
                )}
                {state.reviewing
                  ? t('randomizer.reviewing')
                  : t('randomizer.review_changes', { count: state.selectedProposals.length })}
              </button>
            ))}
        </div>
      </div>
      <form method="dialog" className="modal-backdrop">
        <button onClick={onClose} disabled={state.applying}>
          {t('common:actions.close')}
        </button>
      </form>
    </dialog>
  );
}
