import { AlertTriangle, Eye, EyeOff, X } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { ConflictInfo } from '@/entities/workspace';
import { useDialogSync } from '../../shared/lib/hooks/useDialogSync';
import { formatAppError } from '../../shared/lib/appError';
import {
  DIAGNOSTICS_IGNORED_EVENT,
  readIgnoredCategories,
  toggleIgnoredCategory,
} from '@/shared/lib/diagnosticsIgnore';
import ConflictGroupCard from './ConflictGroupCard';
import ConflictGroupListSidebar from './ConflictGroupListSidebar';
import {
  getConflictGroupName,
  getConflictModName,
  useConflictModalState,
} from './useConflictModalState';

const EMPTY_IGNORED_GROUP_KEYS: ReadonlySet<string> = new Set();

interface ConflictModalProps {
  open: boolean;
  onClose: () => void;
  conflicts: ConflictInfo[];
  gameId: string;
  focusModPath?: string | null;
  refreshConflicts?: () => Promise<ConflictInfo[]>;
  ignoredGroupKeys?: ReadonlySet<string>;
  isIgnoredGroupsLoading?: boolean;
  ignoredGroupsError?: unknown;
  onRetryIgnoredGroups?: () => void;
}

export default function ConflictModal({
  open,
  onClose,
  conflicts,
  gameId,
  focusModPath = null,
  refreshConflicts,
  ignoredGroupKeys = EMPTY_IGNORED_GROUP_KEYS,
  isIgnoredGroupsLoading = false,
  ignoredGroupsError,
  onRetryIgnoredGroups,
}: ConflictModalProps) {
  const { t } = useTranslation(['scanner', 'common', 'settings']);
  const dialogRef = useRef<HTMLDialogElement>(null);
  const [categoryIgnored, setCategoryIgnored] = useState(() =>
    readIgnoredCategories(gameId).has('hash_conflicts'),
  );
  useEffect(() => {
    setCategoryIgnored(readIgnoredCategories(gameId).has('hash_conflicts'));
  }, [gameId]);
  useEffect(() => {
    if (!gameId || typeof window === 'undefined') return;
    const onChanged = (event: Event) => {
      const detail = (event as CustomEvent<{ gameId?: string }>).detail;
      if (!detail?.gameId || detail.gameId === gameId) {
        setCategoryIgnored(readIgnoredCategories(gameId).has('hash_conflicts'));
      }
    };
    window.addEventListener(DIAGNOSTICS_IGNORED_EVENT, onChanged);
    return () => window.removeEventListener(DIAGNOSTICS_IGNORED_EVENT, onChanged);
  }, [gameId]);

  useDialogSync(dialogRef, open);

  const state = useConflictModalState({
    open,
    onClose,
    conflicts,
    gameId,
    focusModPath,
    refreshConflicts,
    ignoredGroupKeys,
  });

  return (
    <dialog
      ref={dialogRef}
      className="modal bg-overlay-mask"
      onCancel={(event) => {
        if (state.isBusy || state.hasPendingChoices) {
          event.preventDefault();
          if (!state.isBusy) state.handleClose();
        }
      }}
      onClose={state.handleClose}
    >
      <div className="modal-box flex h-[min(82dvh,52rem)] max-h-[calc(100dvh-1rem)] w-[calc(100%-1rem)] max-w-6xl flex-col rounded-lg border border-base-content/10 bg-base-100 p-0 shadow-none">
        <header className="flex shrink-0 items-start gap-3 border-b border-base-content/10 px-4 py-4 sm:px-6">
          <AlertTriangle className="mt-0.5 size-[18px] shrink-0 text-warning" aria-hidden="true" />
          <div className="min-w-0 flex-1 pr-2">
            <h3 className="text-base font-medium text-base-content">
              {t('scanner:conflict_modal.title')}
            </h3>
            {focusModPath && (
              <p className="mt-0.5 truncate text-xs text-warning">
                {t('scanner:conflict_modal.inspecting_mod', {
                  name: getConflictModName(focusModPath),
                })}
              </p>
            )}
          </div>
          <button
            type="button"
            className="btn btn-sm btn-square min-h-11 min-w-11 btn-ghost focus-visible:outline focus-visible:outline-2 focus-visible:outline-warning focus-visible:outline-offset-2"
            onClick={state.handleClose}
            disabled={state.isBusy}
            aria-label={t('common:actions.close')}
          >
            <X size={18} />
          </button>
        </header>

        <div className="flex min-h-0 flex-1 flex-col overflow-hidden px-4 py-3 sm:px-6">
          {state.actionError && (
            <div className="alert alert-error mb-3 shrink-0 text-sm" role="alert">
              <span>{state.actionError}</span>
              {state.refreshRequired && (
                <button
                  type="button"
                  className="btn btn-sm btn-ghost"
                  disabled={state.isBusy}
                  onClick={() => void state.retryRefresh()}
                >
                  {t('scanner:conflict_modal.retry_ignored')}
                </button>
              )}
            </div>
          )}

          {Boolean(ignoredGroupsError) && (
            <div className="alert alert-warning mb-3 shrink-0 flex-wrap text-sm" role="alert">
              <span>
                {String(
                  t('scanner:conflict_modal.load_ignored_failed', {
                    error: formatAppError(ignoredGroupsError),
                  }),
                )}
              </span>
              {onRetryIgnoredGroups && (
                <button
                  type="button"
                  className="btn btn-sm min-h-11 btn-ghost"
                  onClick={onRetryIgnoredGroups}
                  disabled={state.isBusy}
                >
                  {t('scanner:conflict_modal.retry_ignored')}
                </button>
              )}
            </div>
          )}

          {conflicts.length === 0 && state.resolvedConflictSets.length === 0 ? (
            <p className="m-auto py-8 text-center text-success" role="status">
              {t('scanner:conflict_modal.empty')}
            </p>
          ) : (
            <div className="flex min-h-0 flex-1 flex-col">
              <div className="flex shrink-0 flex-col gap-3 border-b border-base-content/10 pb-3 sm:flex-row sm:items-center sm:justify-between">
                <div
                  className="flex flex-wrap gap-x-4"
                  role="tablist"
                  aria-label={t('scanner:conflict_modal.filter')}
                >
                  {(['unresolved', 'resolved', 'ignored'] as const).map((filterValue) => (
                    <button
                      key={filterValue}
                      type="button"
                      role="tab"
                      aria-selected={state.filter === filterValue}
                      className={`min-h-11 border-b-2 px-1 text-sm focus-visible:outline focus-visible:outline-2 focus-visible:outline-warning ${
                        state.filter === filterValue
                          ? 'border-warning font-semibold text-base-content'
                          : 'border-transparent text-base-content/65 hover:text-base-content'
                      }`}
                      onClick={() => state.handleSelectFilter(filterValue)}
                      disabled={state.isInteractionDisabled}
                    >
                      {t(`scanner:conflict_modal.filter_${filterValue}`, {
                        count:
                          filterValue === 'unresolved'
                            ? state.unresolvedConflictSets.length
                            : filterValue === 'resolved'
                              ? state.resolvedConflictSets.length
                              : state.ignoredConflictSets.length,
                      })}
                    </button>
                  ))}
                </div>
                {isIgnoredGroupsLoading && (
                  <div
                    className="flex items-center gap-2 text-xs text-base-content/65"
                    role="status"
                  >
                    <span className="loading loading-spinner loading-xs" aria-hidden="true" />
                    {t('scanner:conflict_modal.loading_ignored')}
                  </div>
                )}
              </div>

              {state.displayedConflictSets.length === 0 ? (
                <p className="m-auto py-8 text-center text-sm text-base-content/65" role="status">
                  {t(`scanner:conflict_modal.empty_${state.filter}`)}
                </p>
              ) : (
                <div className="grid min-h-0 flex-1 grid-rows-[minmax(10rem,0.38fr)_minmax(0,1fr)] lg:grid-cols-[18rem_minmax(0,1fr)] lg:grid-rows-1">
                  <ConflictGroupListSidebar
                    filter={state.filter}
                    groupSearch={state.groupSearch}
                    onGroupSearchChange={state.setGroupSearch}
                    displayedConflictSets={state.displayedConflictSets}
                    visibleConflictSets={state.visibleConflictSets}
                    selectedConflictSets={state.selectedConflictSets}
                    unresolvedConflictSets={state.unresolvedConflictSets}
                    activeConflictSet={state.activeConflictSet}
                    selectedGroupKeys={state.selectedGroupKeys}
                    allDisplayedSelected={state.allDisplayedSelected}
                    isBusy={state.isBusy}
                    isInteractionDisabled={state.isInteractionDisabled}
                    getGroupName={getConflictGroupName}
                    onSelectGroups={state.selectGroups}
                    onClearSelection={() => state.setSelectedGroupKeys(new Set())}
                    onIgnoreGroups={state.handleIgnoreGroups}
                    onSelectActiveKey={state.setActiveKey}
                  />

                  <section className="min-h-0 overflow-y-auto py-4 lg:pl-5" aria-live="polite">
                    {state.activeConflictSet && (
                      <ConflictGroupCard
                        key={state.activeConflictSet.key}
                        gameId={gameId}
                        conflictSet={state.activeConflictSet}
                        decisions={state.decisions}
                        appliedPaths={state.appliedPaths}
                        pathErrors={state.pathErrors}
                        disabled={state.isInteractionDisabled}
                        ignored={ignoredGroupKeys.has(state.activeConflictSet.key)}
                        applied={state.filter === 'resolved'}
                        onKeep={(path) => state.handleKeep(state.activeConflictSet!, path)}
                        onDisable={state.handleSelectDisable}
                        onToggleMod={(path, enable) => {
                          if (!enable) {
                            void state.applyDisabledPaths(state.activeConflictSet!, [path]);
                          }
                        }}
                        onOpenFolder={(path) => void state.handleOpenFolder(path)}
                        onIgnoreGroup={() =>
                          void state.handleIgnoreGroups([state.activeConflictSet!], true)
                        }
                        onRestoreGroup={() =>
                          void state.handleIgnoreGroups([state.activeConflictSet!], false)
                        }
                      />
                    )}
                  </section>
                </div>
              )}
            </div>
          )}
        </div>

        {conflicts.length > 0 && (
          <footer className="flex shrink-0 flex-wrap items-center gap-2 border-t border-base-content/10 px-4 py-4 sm:px-6">
            <div className="mr-auto flex flex-wrap items-center gap-3 text-xs text-base-content/65">
              {gameId && (
                <button
                  type="button"
                  className="btn btn-ghost btn-xs gap-1 text-base-content/65"
                  onClick={() => {
                    const next = toggleIgnoredCategory(gameId, 'hash_conflicts');
                    setCategoryIgnored(next);
                  }}
                >
                  {categoryIgnored ? (
                    <>
                      <Eye size={12} aria-hidden="true" />
                      {t('settings:diagnostics.actions.unignore')}
                    </>
                  ) : (
                    <>
                      <EyeOff size={12} aria-hidden="true" />
                      {t('settings:diagnostics.actions.ignore')}
                    </>
                  )}
                </button>
              )}
              {state.hasPendingChoices && (
                <span className="inline-flex flex-wrap items-center">
                  <span>{t('scanner:conflict_modal.unsaved_choices')}</span>
                  <span className="mx-2 text-base-content/35" aria-hidden="true">
                    ·
                  </span>
                  <span>
                    {t('scanner:conflict_modal.disable_count_summary', {
                      count: state.pendingDisableCount,
                    })}
                  </span>
                </span>
              )}
            </div>
            {state.filter === 'unresolved' && state.summary.disablePaths.length > 0 && (
              <button
                type="button"
                className="btn btn-sm min-h-11 btn-ghost"
                onClick={state.handleClearChoices}
                disabled={state.isInteractionDisabled}
              >
                {t('scanner:conflict_modal.clear_choices')}
              </button>
            )}
            <button
              type="button"
              className="btn btn-sm min-h-11 btn-ghost"
              onClick={state.handleClose}
              disabled={state.isBusy}
            >
              {t('common:actions.close')}
            </button>
            {state.filter === 'unresolved' && (
              <button
                type="button"
                className="btn btn-sm min-h-11 btn-primary"
                onClick={() => void state.handleDisable()}
                disabled={
                  state.isBusy ||
                  state.refreshRequired ||
                  state.filter !== 'unresolved' ||
                  state.summary.disablePaths.every((path) => state.appliedPaths.has(path)) ||
                  state.summary.unresolvedCount > 0
                }
              >
                {t('scanner:conflict_modal.apply_next')}
              </button>
            )}
          </footer>
        )}
      </div>
      <div className="modal-backdrop">
        <button
          type="button"
          onClick={state.handleClose}
          disabled={state.isBusy}
          aria-label={t('common:actions.close')}
        />
      </div>
    </dialog>
  );
}
