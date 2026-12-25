import { Loader2 } from 'lucide-react';
import { motion } from 'motion/react';
import { useTranslation } from 'react-i18next';
import type { OnboardingIndexingSnapshotProgress } from '@/shared/api/tauri/bindings';
import { usePrefersReducedMotion } from '../../../../shared/lib/hooks/usePrefersReducedMotion';
import { formatElapsedDuration } from '../../utils/indexingProgress';
import { WindowDragBar } from '@/shared/ui/window/WindowDragBar';
import { EASE_OUT } from './welcomeModel';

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
  const prefersReduced = usePrefersReducedMotion();

  return (
    <div className="relative flex min-h-screen items-center justify-center overflow-hidden bg-base-100 px-6 py-12">
      <div
        aria-hidden="true"
        className="pointer-events-none absolute top-1/2 left-1/2 h-72 w-96 -translate-x-1/2 -translate-y-1/2 rounded-full bg-primary/10 blur-3xl"
      />
      <WindowDragBar />
      <motion.div
        initial={prefersReduced ? false : { opacity: 0, y: 10 }}
        animate={{ opacity: 1, y: 0 }}
        transition={{ duration: 0.34, ease: EASE_OUT }}
        className="relative z-10 w-full max-w-lg"
      >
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
              className="relative h-2 w-full overflow-hidden rounded-full bg-base-300"
              role="progressbar"
              aria-label={progressLabel}
              aria-valuemin={0}
              aria-valuemax={totalUnits}
              aria-valuenow={completedUnits}
            >
              <div
                className="relative h-full overflow-hidden rounded-full bg-primary transition-[width] duration-200 ease-out motion-reduce:transition-none"
                style={{ width: `${progressPercent}%` }}
              >
                <span
                  aria-hidden="true"
                  className="absolute inset-0 animate-pulse bg-gradient-to-r from-transparent via-primary-content/30 to-transparent motion-reduce:animate-none"
                />
              </div>
            </div>
          ) : null}

          <div className="flex items-center justify-between gap-3">
            <p className="text-sm text-base-content/70">{activityText}</p>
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
            {!hasDeterminateProgress && !isActivatingFirstGame && !activityText && (
              <p className="text-sm text-base-content/70">
                {t('onboarding:indexing.waiting_for_stage')}
              </p>
            )}
          </div>
        </div>
      </motion.div>
    </div>
  );
}
