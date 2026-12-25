import { AlertTriangle, LoaderCircle, RotateCcw } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { useBackgroundIndexingStatus } from '@/features/workspace-runtime';

export function OnboardingIndexingIndicator({
  sessions,
}: Pick<ReturnType<typeof useBackgroundIndexingStatus>, 'sessions'>) {
  const { t } = useTranslation('layout');
  const session = sessions.find((candidate) =>
    candidate.games.some((game) => game.phase !== 'Ready'),
  );

  if (!session) return null;

  const needsAttention = session.games.some(
    (game) => game.phase === 'NeedsAttention' || game.phase === 'Failed',
  );

  const label = needsAttention
    ? t('game_selector.indexing.background_attention')
    : t('game_selector.indexing.background', {
        completed: session.completed_games,
        total: session.total_games,
      });
  return (
    <div
      role="status"
      aria-live="polite"
      title={label}
      className="hidden items-center gap-1.5 rounded-md border border-base-content/15 bg-base-content/5 px-2 py-1 text-[11px] font-medium text-base-content/65 md:flex"
    >
      {needsAttention ? (
        <AlertTriangle size={13} className="text-warning" aria-hidden="true" />
      ) : (
        <LoaderCircle
          size={13}
          className="animate-spin motion-reduce:animate-none"
          aria-hidden="true"
        />
      )}
      <span>{label}</span>
    </div>
  );
}

interface RuntimeSyncBadgeProps {
  phase: 'queued' | 'running' | 'failed';
  message?: string | null;
  canRetry: boolean;
  isRetrying: boolean;
  onRetry: () => void;
}

export function RuntimeSyncBadge({
  phase,
  message,
  canRetry,
  isRetrying,
  onRetry,
}: RuntimeSyncBadgeProps) {
  const { t } = useTranslation(['common']);

  return (
    <div
      data-testid="runtime-sync-status"
      role="status"
      aria-live="polite"
      title={
        message ??
        (phase === 'failed'
          ? t('common:reconcile.runtime_sync_failed')
          : t('common:reconcile.runtime_syncing'))
      }
      className={`hidden items-center gap-1.5 rounded-md border px-2 py-1 text-[11px] font-medium md:flex ${
        phase === 'failed'
          ? 'border-warning/30 bg-warning/10 text-warning'
          : 'border-base-content/15 bg-base-content/5 text-base-content/65'
      }`}
    >
      {phase === 'queued' || phase === 'running' ? (
        <LoaderCircle size={13} className="animate-spin" aria-hidden="true" />
      ) : (
        <AlertTriangle size={13} aria-hidden="true" />
      )}
      <span className={phase === 'failed' ? 'max-w-64 truncate' : undefined}>
        {phase === 'failed'
          ? (message ?? t('common:reconcile.runtime_sync_failed'))
          : t('common:reconcile.runtime_syncing')}
      </span>
      {phase === 'failed' && canRetry && (
        <button
          type="button"
          className="btn btn-ghost btn-xs h-5 min-h-0 gap-1 px-1"
          onClick={onRetry}
          disabled={isRetrying}
          aria-label={t('common:actions.retry')}
        >
          <RotateCcw
            size={11}
            className={isRetrying ? 'animate-spin' : undefined}
            aria-hidden="true"
          />
          {t('common:actions.retry')}
        </button>
      )}
    </div>
  );
}
