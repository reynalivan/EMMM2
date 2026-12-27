import { formatAppError } from '../../shared/lib/appError';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { changeAppLanguage } from '@/shared/i18n/config';
import { commands } from '../../shared/api/tauri/bindings';
import { open } from '@tauri-apps/plugin-dialog';
import { Search, FolderOpen, Loader2, AlertCircle, Globe } from 'lucide-react';
import { motion } from 'motion/react';
import type { GameConfig } from '@/entities/game';
import { pathsEqual } from '../../shared/lib/pathKey';
import { usePrefersReducedMotion } from '../../shared/lib/hooks/usePrefersReducedMotion';
import { WindowDragBar } from '@/shared/ui/window/WindowDragBar';
import { ManualSetupForm } from './components/ManualSetupForm';
import { AutoDetectResult } from './components/AutoDetectResult';
import SmartDemoStrip from './components/welcome/SmartDemoStrip';
import AnimatedLogo from './components/welcome/AnimatedLogo';
import { useOnboardingIndexingFlow } from './hooks/useOnboardingIndexingFlow';

import { WelcomeIndexingProgress } from './components/welcome/WelcomeIndexingProgress';
import {
  activityTranslationKey,
  displayRootName,
  EASE_OUT,
  RECONCILE_PHASE_COUNT,
  reconcileStep,
  type Screen,
} from './components/welcome/welcomeModel';

export default function WelcomeScreen({
  onComplete,
}: {
  onComplete: (
    games: GameConfig[],
    startBackgroundIndexing: () => Promise<void>,
  ) => void | Promise<void>;
}) {
  const { t, i18n } = useTranslation(['welcome', 'onboarding']);
  const [view, setView] = useState<Screen>('welcome');
  const [isScanning, setIsScanning] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [detectedGames, setDetectedGames] = useState<GameConfig[]>([]);
  const [xxmiRoot, setXxmiRoot] = useState<string>();
  const [selectedExecutables, setSelectedExecutables] = useState<ReadonlyMap<string, string>>(
    new Map(),
  );
  const [shareDiagnostics, setShareDiagnostics] = useState(true);
  const prefersReduced = usePrefersReducedMotion();
  const { isIndexing, isActivatingFirstGame, snapshotProgress, diskProgress, handleFinalize } =
    useOnboardingIndexingFlow({
      shareDiagnostics,
      setError,
      onComplete,
    });

  const beat = (delay: number, y = 12) =>
    prefersReduced
      ? { initial: false as const, animate: { opacity: 1 } }
      : {
          initial: { opacity: 0, y },
          animate: { opacity: 1, y: 0, transition: { duration: 0.38, delay, ease: EASE_OUT } },
        };

  const handleSelectLanguage = (lang: string) => {
    void changeAppLanguage(lang);
    void commands.setLanguage(lang).catch(() => undefined);
  };

  const handleAutoDetect = async () => {
    setError(null);
    try {
      const selectedPath = await open({
        directory: true,
        multiple: false,
        title: t('onboarding:welcome.select_folder_title'),
      });

      if (!selectedPath) return;

      setIsScanning(true);
      setView('auto-detect');

      const games = await commands.autoDetectGames(selectedPath);

      setXxmiRoot(selectedPath);
      setDetectedGames(games);
      setView('result');
    } catch (err) {
      setError(formatAppError(err));
      setView('welcome');
    } finally {
      setIsScanning(false);
    }
  };

  const handleManualComplete = (game: GameConfig, selectedExecutable?: string) => {
    const duplicate = detectedGames.find((g) =>
      pathsEqual(g.instance_path || g.mod_path, game.instance_path || game.mod_path),
    );

    if (duplicate) {
      setError(t('onboarding:welcome.duplicate_error', { name: duplicate.name }));
      return; // Do NOT navigate away — stay on the manual form
    }

    setError(null);
    if (selectedExecutable) {
      setSelectedExecutables((current) => new Map(current).set(game.id, selectedExecutable));
    }
    setDetectedGames((prev) => [...prev, game]);
    setView('result');
  };

  const handleRemoveGame = (gameId: string) => {
    setSelectedExecutables((current) => {
      const selected = new Map(current);
      selected.delete(gameId);
      return selected;
    });
    const remaining = detectedGames.filter((g) => g.id !== gameId);
    setDetectedGames(remaining);
    if (remaining.length === 0) {
      setView('welcome');
    }
  };

  // == Welcome View ==
  if (view === 'welcome') {
    return (
      <div className="relative flex min-h-screen w-full flex-col items-center justify-center overflow-x-hidden bg-base-100 px-6 py-16">
        <div
          aria-hidden="true"
          className="pointer-events-none absolute -top-28 left-1/2 h-72 w-[38rem] -translate-x-1/2 rounded-full bg-primary/10 blur-3xl"
        />
        <WindowDragBar />
        {/* Language Selector */}
        <div className="absolute top-12 right-6 z-40">
          <div className="dropdown dropdown-end">
            <div
              tabIndex={0}
              role="button"
              className="btn btn-ghost btn-sm btn-circle text-base-content/70 hover:text-base-content"
              aria-label={t('onboarding:welcome.language.change')}
            >
              <Globe size={18} />
            </div>
            <div className="dropdown-content z-[var(--workspace-layer-popover)] mt-2 w-40 rounded-box border border-base-content/10 bg-base-100 shadow-none">
              <ul tabIndex={0} className="menu w-full p-2">
                <li>
                  <button
                    onClick={() => handleSelectLanguage('en')}
                    className={i18n.language.startsWith('en') ? 'active' : ''}
                  >
                    {t('onboarding:welcome.language.options.en')}
                  </button>
                </li>
                <li>
                  <button
                    onClick={() => handleSelectLanguage('id')}
                    className={i18n.language.startsWith('id') ? 'active' : ''}
                  >
                    {t('onboarding:welcome.language.options.id')}
                  </button>
                </li>
                <li>
                  <button
                    onClick={() => handleSelectLanguage('zh')}
                    className={i18n.language.startsWith('zh') ? 'active' : ''}
                  >
                    {t('onboarding:welcome.language.options.zh')}
                  </button>
                </li>
                <li>
                  <button
                    onClick={() => handleSelectLanguage('ko')}
                    className={i18n.language.startsWith('ko') ? 'active' : ''}
                  >
                    {t('onboarding:welcome.language.options.ko')}
                  </button>
                </li>
                <li>
                  <button
                    onClick={() => handleSelectLanguage('ja')}
                    className={i18n.language.startsWith('ja') ? 'active' : ''}
                  >
                    {t('onboarding:welcome.language.options.ja')}
                  </button>
                </li>
              </ul>
            </div>
          </div>
        </div>

        <div className="z-10 my-auto flex w-full max-w-4xl flex-col gap-6 py-6">
          {/* Logo & Title */}
          <motion.div
            {...beat(0, 10)}
            className="flex items-center justify-center gap-3.5 text-center"
          >
            <div className="flex h-12 w-12 shrink-0 items-center justify-center">
              <AnimatedLogo />
            </div>
            <div className="flex flex-col justify-center">
              <h1 className="text-2xl font-semibold tracking-tight text-base-content sm:text-3xl">
                {t('onboarding:welcome.title')}
              </h1>
              <p className="mt-1 text-sm text-base-content/70 sm:text-base">
                {t('onboarding:welcome.subtitle')}
              </p>
            </div>
          </motion.div>

          <motion.div {...beat(0.06, 14)}>
            <SmartDemoStrip />
          </motion.div>

          {/* Error Alert */}
          {error && (
            <motion.div
              {...beat(0, 6)}
              role="alert"
              className="alert alert-error alert-soft mx-auto w-full max-w-3xl text-left text-sm"
            >
              <AlertCircle className="size-[18px] shrink-0" />
              <span>{error}</span>
            </motion.div>
          )}

          {/* CTA Buttons */}
          <motion.div {...beat(0.12, 12)} className="mx-auto w-full max-w-3xl space-y-3">
            <div className="flex flex-col gap-3 sm:flex-row">
              <div
                className="tooltip tooltip-bottom flex min-w-0 flex-1"
                data-tip={t('onboarding:welcome.auto_detect_tip')}
              >
                <motion.button
                  id="btn-auto-detect"
                  whileTap={prefersReduced ? undefined : { scale: 0.985 }}
                  className="btn btn-primary h-12 w-full min-w-0 gap-2 border-0 px-4 shadow-sm shadow-primary/20 transition-all duration-150 hover:-translate-y-0.5 hover:shadow-md hover:shadow-primary/25 motion-reduce:hover:translate-y-0"
                  onClick={handleAutoDetect}
                >
                  <Search className="size-[18px] shrink-0" />
                  <span className="min-w-0 flex-1 truncate text-left">
                    {t('onboarding:welcome.auto_detect')}
                  </span>
                </motion.button>
              </div>

              <motion.button
                id="btn-manual-setup"
                whileTap={prefersReduced ? undefined : { scale: 0.985 }}
                className="btn btn-ghost h-12 min-w-0 flex-1 gap-2 border border-base-content/10 bg-base-200/40 px-4 transition-all duration-150 hover:-translate-y-0.5 hover:border-base-content/20 hover:bg-base-200 motion-reduce:hover:translate-y-0"
                onClick={() => {
                  setError(null);
                  setView('manual');
                }}
              >
                <FolderOpen className="size-[18px] shrink-0" />
                <span className="min-w-0 flex-1 truncate text-left">
                  {t('onboarding:welcome.manual_setup')}
                </span>
              </motion.button>
            </div>

            <p className="text-sm text-base-content/65">{t('onboarding:welcome.description')}</p>
          </motion.div>
          <motion.label
            {...beat(0.18, 10)}
            className="mx-auto flex w-full max-w-3xl cursor-pointer items-center gap-3 rounded-lg border border-base-content/10 bg-base-200/40 px-3 py-2 text-left transition-colors duration-150 hover:border-base-content/20"
            htmlFor="onboarding-anonymous-diagnostics"
          >
            <input
              id="onboarding-anonymous-diagnostics"
              type="checkbox"
              className="toggle toggle-sm toggle-primary shrink-0"
              aria-labelledby="onboarding-diagnostics-title"
              aria-describedby="onboarding-diagnostics-description"
              checked={shareDiagnostics}
              onChange={(event) => setShareDiagnostics(event.target.checked)}
            />
            <span>
              <span id="onboarding-diagnostics-title" className="block text-sm font-medium">
                {t('onboarding:welcome.diagnostics.title')}
              </span>
              <span
                id="onboarding-diagnostics-description"
                className="block text-xs leading-4 text-base-content/70"
              >
                {t('onboarding:welcome.diagnostics.description')}
              </span>
            </span>
          </motion.label>
        </div>
      </div>
    );
  }

  // == Scanning State ==
  if (view === 'auto-detect' && isScanning) {
    return (
      <div className="relative flex min-h-screen items-center justify-center overflow-hidden bg-base-100 px-6 py-12">
        <div
          aria-hidden="true"
          className="pointer-events-none absolute top-1/2 left-1/2 h-64 w-64 -translate-x-1/2 -translate-y-1/2 rounded-full bg-primary/10 blur-3xl"
        />
        <WindowDragBar />
        <motion.div {...beat(0, 8)} className="relative z-10 w-full max-w-md space-y-5 text-center">
          <div className="relative mx-auto flex h-14 w-14 items-center justify-center">
            <span
              aria-hidden="true"
              className="absolute inset-0 animate-ping rounded-2xl bg-primary/20 motion-reduce:animate-none"
            />
            <div className="relative h-12 w-12">
              <AnimatedLogo />
            </div>
          </div>
          <div>
            <div className="flex items-center justify-center gap-2">
              <Loader2 className="size-4 animate-spin text-primary motion-reduce:animate-none" />
              <h2 className="text-xl font-medium">{t('onboarding:scanning.title')}</h2>
            </div>
            <p className="mt-2 text-sm text-base-content/70">{t('onboarding:scanning.subtitle')}</p>
          </div>
        </motion.div>
      </div>
    );
  }

  // == Indexing State ==
  if (isIndexing) {
    const activeGame = detectedGames[0];
    const activeDiskProgress =
      !isActivatingFirstGame && diskProgress?.game_id === activeGame?.id ? diskProgress : null;
    const isPreparing =
      !isActivatingFirstGame &&
      (snapshotProgress?.phase === 'Metadata' || snapshotProgress?.phase === 'Classifying');
    const isRechecking = !isActivatingFirstGame && snapshotProgress?.phase === 'Rechecking';
    const snapshotRootProgress = isPreparing ? snapshotProgress : null;
    const diskRootProgress = activeDiskProgress;
    const totalUnits = isActivatingFirstGame
      ? 0
      : snapshotRootProgress
        ? snapshotRootProgress.total_roots
        : (diskRootProgress?.total_units ?? 0);
    const completedUnits = isActivatingFirstGame
      ? 0
      : snapshotRootProgress
        ? snapshotRootProgress.completed_roots
        : (diskRootProgress?.completed_units ?? 0);
    const isProjecting = activeDiskProgress?.phase === 'Projecting';
    const hasDeterminateProgress =
      totalUnits > 0 &&
      (isPreparing || activeDiskProgress?.phase === 'ScanningRoots' || isProjecting);
    const progressPercent = hasDeterminateProgress
      ? Math.round((completedUnits / totalUnits) * 100)
      : null;
    const gameName = activeGame?.name ?? '';
    const activeRoot = displayRootName(
      snapshotRootProgress?.current_root ?? diskRootProgress?.current_root,
    );
    const activityKey = activityTranslationKey(activeDiskProgress?.phase, activeRoot);
    const activityText = isActivatingFirstGame
      ? t('onboarding:indexing.activity.activating_first_game')
      : isPreparing
        ? t(
            `onboarding:indexing.preparation.${snapshotProgress?.phase === 'Metadata' ? 'metadata' : 'classifying'}`,
          )
        : isRechecking
          ? t('onboarding:indexing.preparation.rechecking')
          : t(`onboarding:indexing.activity.${activityKey}`, {
              folder: activeRoot,
              step: reconcileStep(activeDiskProgress?.phase),
              total: RECONCILE_PHASE_COUNT,
            });
    const progressLabel = isPreparing
      ? t('onboarding:indexing.preparation_progress')
      : t('onboarding:indexing.phase_progress');

    return (
      <WelcomeIndexingProgress
        isActivatingFirstGame={isActivatingFirstGame}
        isPreparing={isPreparing}
        isProjecting={isProjecting}
        hasDeterminateProgress={hasDeterminateProgress}
        progressLabel={progressLabel}
        progressPercent={progressPercent}
        completedUnits={completedUnits}
        totalUnits={totalUnits}
        activityText={activityText}
        totalGames={snapshotProgress?.total_games || detectedGames.length}
        gameName={gameName}
        snapshotProgress={snapshotProgress}
        activeRoot={activeRoot}
      />
    );
  }

  if (view === 'manual') {
    return (
      <ManualSetupForm
        onBack={() => {
          if (detectedGames.length > 0) {
            setView('result');
          } else {
            setView('welcome');
          }
        }}
        onSuccess={handleManualComplete}
      />
    );
  }

  if (view === 'result') {
    return (
      <AutoDetectResult
        games={detectedGames}
        xxmiRoot={xxmiRoot}
        externalError={error}
        selectedExecutables={selectedExecutables}
        onDraftChange={(games, selected) => {
          setDetectedGames(games);
          setSelectedExecutables(selected);
        }}
        onConfirm={handleFinalize}
        onBack={() => {
          setDetectedGames([]);
          setSelectedExecutables(new Map());
          setError(null);
          setView('welcome');
        }}
        onAddMore={() => {
          setError(null);
          setView('manual');
        }}
        onRemoveGame={handleRemoveGame}
      />
    );
  }

  return null;
}
