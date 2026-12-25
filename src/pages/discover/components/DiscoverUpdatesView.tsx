import { useMemo, useState } from 'react';
import {
  AlertCircle,
  ArrowUpCircle,
  CheckCircle2,
  Loader2,
  RefreshCw,
  RotateCcw,
  Settings2,
  Square,
} from 'lucide-react';
import { useTranslation } from 'react-i18next';
import {
  CarryoverOptionsControl,
  DEFAULT_UPDATE_CARRYOVER,
  useCheckModUpdates,
  useModUpdates,
} from '@/entities/mod';
import type { UpdateCarryoverOptions } from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { DiscoverAutoUpdateBackfillCard } from './DiscoverAutoUpdateBackfillCard';
import { DiscoverBackupsSection } from './updates/DiscoverBackupsSection';
import { DiscoverUpdateRow } from './updates/DiscoverUpdateRow';
import { useDiscoverBatchUpdates } from './updates/useDiscoverBatchUpdates';

interface DiscoverUpdatesViewProps {
  gameId: string;
  safeModeActive: boolean;
  isOffline: boolean;
}

export function DiscoverUpdatesView({
  gameId,
  safeModeActive,
  isOffline,
}: DiscoverUpdatesViewProps) {
  const { t } = useTranslation('discover');
  const {
    data: updates = [],
    isLoading: loadingUpdates,
    isError: updatesError,
    error: updatesErrorObj,
    refetch: refetchUpdates,
  } = useModUpdates(gameId);
  const checkMutation = useCheckModUpdates(gameId);
  const [carryover, setCarryover] = useState<UpdateCarryoverOptions>(DEFAULT_UPDATE_CARRYOVER);
  const [toolsOpen, setToolsOpen] = useState(false);

  const visibleUpdates = useMemo(
    () => updates.filter((u) => !(safeModeActive && !u.is_safe)),
    [updates, safeModeActive],
  );
  const availableUpdates = useMemo(
    () => visibleUpdates.filter((u) => u.status === 'available'),
    [visibleUpdates],
  );

  const batch = useDiscoverBatchUpdates({ gameId, isOffline, visibleUpdates, carryover });

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-base-content/10 bg-base-200 px-5 py-4">
        <div className="min-w-0">
          <h2 className="text-sm font-semibold text-base-content">{t('updates.title')}</h2>
          <p className="mt-0.5 text-xs text-base-content/65">{t('updates.subtitle')}</p>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <button
            type="button"
            disabled={checkMutation.isPending || batch.isRunningBatch || isOffline}
            onClick={() => checkMutation.mutate({ force: true })}
            className="btn btn-ghost btn-sm gap-1.5 border border-base-content/10"
          >
            <RefreshCw
              className={`h-3.5 w-3.5 ${checkMutation.isPending ? 'animate-spin' : ''}`}
              aria-hidden="true"
            />
            <span>{checkMutation.isPending ? t('updates.checking') : t('updates.check_now')}</span>
          </button>

          <button
            type="button"
            disabled={availableUpdates.length === 0 || batch.isRunningBatch || isOffline}
            onClick={() => batch.setConfirmUpdateAll(true)}
            className="btn btn-primary btn-sm gap-1.5"
          >
            {batch.isRunningBatch ? (
              <>
                <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
                <span>{t('updates.status_updating')}</span>
              </>
            ) : (
              <>
                <ArrowUpCircle className="h-3.5 w-3.5" aria-hidden="true" />
                <span>
                  {t('updates.update_all')}
                  {availableUpdates.length > 0 ? ` (${availableUpdates.length})` : ''}
                </span>
              </>
            )}
          </button>

          <button
            type="button"
            onClick={() => setToolsOpen((open) => !open)}
            aria-expanded={toolsOpen}
            className={`btn btn-sm gap-1.5 ${
              toolsOpen ? 'btn-neutral' : 'btn-ghost border border-base-content/10'
            }`}
          >
            <Settings2 className="h-3.5 w-3.5" aria-hidden="true" />
            <span>{t('updates.tools_btn')}</span>
          </button>
        </div>
      </div>

      {toolsOpen && (
        <div className="space-y-3">
          <DiscoverAutoUpdateBackfillCard gameId={gameId} isOffline={isOffline} />
          {visibleUpdates.length > 0 && (
            <div className="rounded-xl border border-base-content/10 bg-base-200/60 px-4 py-3 text-xs text-base-content/80">
              <div className="mb-2 font-medium text-base-content/75">
                {t('updates.carryover.summary', 'Keep your settings on update')}
              </div>
              <CarryoverOptionsControl
                value={carryover}
                onChange={setCarryover}
                disabled={batch.isRunningBatch || batch.retryingId !== null}
                labelPrefix="discover:updates.carryover"
                className="flex flex-wrap items-center gap-x-4 gap-y-1.5 text-xs text-base-content/80"
              />
            </div>
          )}
        </div>
      )}

      {batch.confirmUpdateAll && !batch.isRunningBatch && (
        <div
          role="alertdialog"
          aria-labelledby="confirm-update-all-title"
          className="rounded-xl border border-primary/35 bg-primary/10 p-4"
        >
          <h3 id="confirm-update-all-title" className="text-xs font-semibold text-base-content">
            {t('updates.confirm_title', { count: availableUpdates.length })}
          </h3>
          <p className="mt-1 text-xs text-base-content/75">{t('updates.confirm_desc')}</p>
          <div className="mt-3 flex flex-wrap items-center gap-2">
            <button
              type="button"
              onClick={() => void batch.runSequentialUpdates(availableUpdates)}
              className="btn btn-primary btn-xs"
            >
              {t('updates.confirm_proceed')}
            </button>
            <button
              type="button"
              onClick={() => batch.setConfirmUpdateAll(false)}
              className="btn btn-ghost btn-xs border border-base-content/10"
            >
              {t('updates.confirm_cancel')}
            </button>
          </div>
        </div>
      )}

      {batch.isRunningBatch && batch.batchProgress && (
        <div className="space-y-1.5 rounded-xl border border-base-content/10 bg-base-200 px-4 py-3">
          <div className="flex flex-wrap items-center justify-between gap-2 text-xs text-base-content/80 tabular-nums">
            <span>
              {batch.stopRequested
                ? t('updates.stopping_after_current')
                : t('updates.updating_all', {
                    current: batch.batchProgress.current,
                    total: batch.batchProgress.total,
                  })}
            </span>
            <div className="flex items-center gap-2">
              <span className="font-mono">
                {Math.round(
                  (batch.batchProgress.current / Math.max(1, batch.batchProgress.total)) * 100,
                )}
                %
              </span>
              <button
                type="button"
                disabled={batch.stopRequested}
                onClick={batch.requestStop}
                className="btn btn-ghost btn-xs gap-1 border border-base-content/15 text-error"
              >
                <Square className="h-3 w-3" aria-hidden="true" />
                <span>{batch.stopRequested ? t('updates.stopping') : t('updates.stop_batch')}</span>
              </button>
            </div>
          </div>
          <progress
            className="progress progress-primary h-1.5 w-full"
            value={batch.batchProgress.current}
            max={batch.batchProgress.total}
          />
        </div>
      )}

      {batch.failedItems.length > 0 && (
        <section className="space-y-2.5 rounded-xl border border-error/35 bg-error/5 p-4">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2 text-xs font-semibold text-error">
              <AlertCircle className="h-4 w-4 shrink-0" aria-hidden="true" />
              <span>{t('updates.failed_section', { count: batch.failedItems.length })}</span>
            </div>
            {batch.failedItems.length > 1 && (
              <button
                type="button"
                disabled={batch.isRunningBatch || isOffline}
                onClick={batch.handleRetryAllFailed}
                className="btn btn-error btn-outline btn-xs gap-1"
              >
                <RotateCcw className="h-3 w-3" aria-hidden="true" />
                <span>{t('updates.retry_failed')}</span>
              </button>
            )}
          </div>

          <div className="space-y-2">
            {batch.failedItems.map((failed) => (
              <div
                key={failed.modId}
                className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-error/25 bg-base-100 px-3 py-2.5 text-xs"
              >
                <div className="min-w-0 flex-1">
                  <div className="truncate font-medium text-base-content">{failed.modName}</div>
                  <div className="mt-0.5 break-words text-[11px] text-error">{failed.error}</div>
                </div>
                <button
                  type="button"
                  disabled={batch.isRunningBatch || batch.retryingId === failed.modId || isOffline}
                  onClick={() => void batch.handleSingleUpdateOrRetry(failed.modId, failed.modName)}
                  className="btn btn-error btn-xs shrink-0 gap-1"
                >
                  {batch.retryingId === failed.modId ? (
                    <Loader2 className="h-3 w-3 animate-spin" aria-hidden="true" />
                  ) : (
                    <RotateCcw className="h-3 w-3" aria-hidden="true" />
                  )}
                  <span>{t('updates.try_again')}</span>
                </button>
              </div>
            ))}
          </div>
        </section>
      )}

      {loadingUpdates ? (
        <div className="space-y-2.5">
          {Array.from({ length: 3 }).map((_, idx) => (
            <div
              key={idx}
              className="h-16 animate-pulse rounded-xl bg-base-200 motion-reduce:animate-none"
            />
          ))}
        </div>
      ) : updatesError ? (
        <div
          role="alert"
          className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-error/35 bg-error/5 p-4 text-xs text-error"
        >
          <div className="flex min-w-0 items-center gap-2">
            <AlertCircle className="h-4 w-4 shrink-0" aria-hidden="true" />
            <span className="break-words">{formatAppError(updatesErrorObj)}</span>
          </div>
          <button
            type="button"
            onClick={() => void refetchUpdates()}
            className="btn btn-error btn-outline btn-xs shrink-0 gap-1"
          >
            <RotateCcw className="h-3 w-3" aria-hidden="true" />
            <span>{t('retry')}</span>
          </button>
        </div>
      ) : availableUpdates.length === 0 ? (
        <div className="flex flex-col items-center rounded-2xl border border-dashed border-base-300 bg-base-200/50 p-10 text-center">
          <CheckCircle2 className="mb-2.5 h-8 w-8 text-success/75" aria-hidden="true" />
          <h3 className="text-sm font-semibold text-base-content">{t('updates.empty_title')}</h3>
          <p className="mt-1 max-w-md text-xs text-base-content/65">{t('updates.empty_desc')}</p>
        </div>
      ) : (
        <div className="space-y-2">
          {availableUpdates.map((item) => (
            <DiscoverUpdateRow
              key={item.mod_id}
              item={item}
              state={batch.batchStates[item.mod_id]}
              selectedFileId={batch.selectedFileIds[item.mod_id]}
              isRunningBatch={batch.isRunningBatch}
              retryingId={batch.retryingId}
              isOffline={isOffline}
              onSelectFile={(modId, fileId) =>
                batch.setSelectedFileIds((prev) => ({ ...prev, [modId]: fileId }))
              }
              onUpdate={(modId, modName) => void batch.handleSingleUpdateOrRetry(modId, modName)}
            />
          ))}
        </div>
      )}

      <DiscoverBackupsSection gameId={gameId} isRunningBatch={batch.isRunningBatch} />
    </div>
  );
}
