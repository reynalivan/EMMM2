import { Loader2 } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { OnboardingIndexingSnapshotProgress } from '@/shared/api/tauri/bindings';
import { formatElapsedDuration } from '../../utils/indexingProgress';

interface WelcomeIndexingProgressProps {
  isActivatingFirstGame: boolean;
  isPreparing: boolean;
  isProjecting: boolean;
  hasDeterminateProgress: boolean;
  progressLabel: string;
  progressPercent: number | null;
  completedUnits: number;
  totalUnits: number;
  activityText: string;
  totalGames: number;
  gameName: string;
  snapshotProgress: OnboardingIndexingSnapshotProgress | null;
  activeRoot: string | null;
}

export function WelcomeIndexingProgress({
  isActivatingFirstGame,
  isPreparing,
  isProjecting,
  hasDeterminateProgress,
  progressLabel,
  progressPercent,
  completedUnits,
  totalUnits,
  activityText,
  totalGames,
  gameName,
  snapshotProgress,
  activeRoot,
}: WelcomeIndexingProgressProps) {
  const { t } = useTranslation(['onboarding']);

  return (
    <div className="flex min-h-screen items-center justify-center bg-base-100 px-6 py-12">
      <div className="w-full max-w-lg">
        {/* Header */}
        <div className="mb-6 flex items-center gap-3">
          {!isActivatingFirstGame && (
            <Loader2 className="size-[18px] shrink-0 animate-spin text-base-content/60 motion-reduce:animate-none" />
          )}
          <h2 className="text-xl font-medium text-base-content">
            {t(
              isActivatingFirstGame
                ? 'onboarding:indexing.activating_title'
                : 'onboarding:indexing.title',
            )}
          </h2>
        </div>

        {/* Progress Section */}
        <div
          className="space-y-4 rounded-xl border border-base-content/10 bg-base-200/50 p-5"
          aria-live="polite"
          aria-busy
        >
          <div className="flex flex-wrap items-baseline justify-between gap-2">
            <span className="text-sm font-medium text-base-content/70">{progressLabel}</span>
            {hasDeterminateProgress && (
              <span className="text-sm font-medium tabular-nums text-base-content">
                {t(
                  isProjecting
                    ? 'onboarding:indexing.mods_complete'
                    : 'onboarding:indexing.folders_complete',
                  {
                    completed: completedUnits,
                    total: totalUnits,
                  },
                )}
              </span>
            )}
          </div>

          {hasDeterminateProgress && progressPercent !== null ? (
            <div
              className="relative h-2 w-full overflow-hidden rounded-sm bg-base-300"
              role="progressbar"
              aria-label={progressLabel}
              aria-valuemin={0}
              aria-valuemax={totalUnits}
              aria-valuenow={completedUnits}
            >
              <div
                className="absolute bottom-0 left-0 top-0 bg-primary transition-[width] duration-150 ease-out motion-reduce:transition-none"
                style={{ width: `${progressPercent}%` }}
              />
            </div>
          ) : null}

          <div className="flex items-center justify-between gap-3">
            <p className="text-sm text-base-content/70">{activityText}</p>
            {!hasDeterminateProgress && (
              <Loader2 className="size-4 shrink-0 animate-spin text-base-content/50 motion-reduce:animate-none" />
            )}
          </div>

          <div className="space-y-2 border-t border-base-content/10 pt-4 text-left">
            <p className="text-sm font-medium text-base-content">
              {t('onboarding:indexing.game_progress', {
                current: 1,
                total: totalGames,
                game: gameName,
              })}
            </p>
            {isPreparing && snapshotProgress && (
              <div className="space-y-1 text-sm text-base-content/70">
                {snapshotProgress.phase === 'Classifying' && (
                  <p>
                    {t('onboarding:indexing.folders_classified', {
                      count: snapshotProgress.folders_classified,
                    })}
                  </p>
                )}
                {activeRoot && <p>{t('onboarding:indexing.current_root', { root: activeRoot })}</p>}
                <p>
                  {t('onboarding:indexing.elapsed', {
                    duration: formatElapsedDuration(snapshotProgress.elapsed_ms),
                  })}
                </p>
              </div>
            )}
            {!hasDeterminateProgress && !isActivatingFirstGame && (
              <p className="text-sm text-base-content/70">
                {t('onboarding:indexing.waiting_for_stage')}
              </p>
            )}
          </div>
        </div>
      </div>
    </div>
  );
}
