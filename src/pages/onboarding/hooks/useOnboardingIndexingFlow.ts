import { useEffect, useRef, useState } from 'react';
import { listen } from '@tauri-apps/api/event';
import { useTranslation } from 'react-i18next';
import type { GameConfig } from '@/entities/game';
import {
  commands,
  type OnboardingIndexingSnapshotProgress,
} from '../../../shared/api/tauri/bindings';
import { formatAppError } from '../../../shared/lib/appError';
import { setFrontendTelemetryEnabled } from '../../../shared/lib/telemetry';
import { isAppliedReconcileStatus, SNAPSHOT_PHASE_ORDER } from '../components/welcome/welcomeModel';
import { useOnboardingDiskProgress } from './useOnboardingDiskProgress';

interface UseOnboardingIndexingFlowOptions {
  shareDiagnostics: boolean;
  setError: (error: string | null) => void;
  onComplete: (
    games: GameConfig[],
    startBackgroundIndexing: () => Promise<void>,
  ) => void | Promise<void>;
}

export function useOnboardingIndexingFlow({
  shareDiagnostics,
  setError,
  onComplete,
}: UseOnboardingIndexingFlowOptions) {
  const { t } = useTranslation(['onboarding']);
  const [isIndexing, setIsIndexing] = useState(false);
  const [isActivatingFirstGame, setIsActivatingFirstGame] = useState(false);
  const [snapshotProgress, setSnapshotProgress] =
    useState<OnboardingIndexingSnapshotProgress | null>(null);
  const indexingSessionRef = useRef<string | null>(null);
  const indexingGameIdRef = useRef<string | null>(null);
  const indexingInFlightRef = useRef(false);
  const snapshotListenerReadyRef = useRef<Promise<void> | null>(null);
  const subscribeSnapshotRef = useRef<(() => Promise<void>) | null>(null);
  const lastSnapshotRef = useRef<OnboardingIndexingSnapshotProgress | null>(null);

  const {
    progress: diskProgress,
    start: startDiskProgress,
    stop: stopDiskProgress,
  } = useOnboardingDiskProgress();

  useEffect(() => {
    if (!diskProgress) return;
    const isScanningPhase =
      diskProgress.phase === 'DiscoveringRoots' || diskProgress.phase === 'ScanningRoots';
    setSnapshotProgress((current) =>
      current?.phase === 'Rechecking' && isScanningPhase ? current : null,
    );
  }, [diskProgress]);

  useEffect(() => {
    let mounted = true;
    let unlisten: (() => void) | undefined;

    const subscribe = () => {
      const ready = listen<OnboardingIndexingSnapshotProgress>(
        'onboarding_indexing:snapshot_progress',
        ({ payload }) => {
          if (!mounted || !indexingInFlightRef.current) return;
          if (!indexingSessionRef.current || indexingSessionRef.current !== payload.session_id)
            return;
          if (payload.game_id !== indexingGameIdRef.current) return;
          const previous = lastSnapshotRef.current;
          if (previous) {
            if (SNAPSHOT_PHASE_ORDER[payload.phase] < SNAPSHOT_PHASE_ORDER[previous.phase]) return;
            if (
              payload.phase === previous.phase &&
              (payload.elapsed_ms < previous.elapsed_ms ||
                payload.completed_roots < previous.completed_roots ||
                payload.folders_classified < previous.folders_classified)
            )
              return;
          }
          lastSnapshotRef.current = payload;
          setSnapshotProgress(payload);
        },
      ).then((stop) => {
        if (mounted) unlisten = stop;
        else stop();
      });
      snapshotListenerReadyRef.current = ready;
      void ready.catch((error: unknown) => {
        if (mounted) console.error('Failed to subscribe to onboarding preparation progress', error);
      });
      return ready;
    };
    subscribeSnapshotRef.current = subscribe;
    void subscribe();

    return () => {
      mounted = false;
      subscribeSnapshotRef.current = null;
      unlisten?.();
    };
  }, []);

  useEffect(() => {
    return () => {
      const sessionId = indexingSessionRef.current;
      indexingInFlightRef.current = false;
      indexingSessionRef.current = null;
      indexingGameIdRef.current = null;
      if (sessionId) {
        void commands.cancelOnboardingIndexing(sessionId).catch((cancelError) => {
          console.warn(
            '[onboarding] failed to cancel indexing session during unmount:',
            cancelError,
          );
        });
      }
    };
  }, []);

  const handleFinalize = async (games: GameConfig[]) => {
    if (indexingInFlightRef.current) return;
    let sessionId: string | null = null;
    let handedOffToBackground = false;
    try {
      setError(null);
      setIsIndexing(true);
      setSnapshotProgress(null);
      lastSnapshotRef.current = null;
      indexingInFlightRef.current = true;
      indexingGameIdRef.current = games[0]?.id ?? null;

      const snapshotReady = snapshotListenerReadyRef.current ?? subscribeSnapshotRef.current?.();
      if (!snapshotReady) throw new Error('Onboarding preparation listener is not mounted');
      try {
        await snapshotReady;
      } catch (listenerError) {
        snapshotListenerReadyRef.current = null;
        throw listenerError;
      }
      if (!indexingInFlightRef.current) return;

      if (shareDiagnostics) {
        await commands.setTelemetryEnabled(true);
        setFrontendTelemetryEnabled(true);
      }

      // Save the games to DB — this is mandatory
      await commands.saveOnboardingGames(games);
      const session = await commands.beginOnboardingIndexing(games.map((game) => game.id));
      const currentSessionId = session.session_id;
      sessionId = currentSessionId;
      indexingSessionRef.current = currentSessionId;
      setSnapshotProgress(null);

      const [firstGame, ...backgroundGames] = games;
      if (!firstGame) {
        throw new Error('At least one game is required for onboarding indexing');
      }

      await startDiskProgress(currentSessionId, firstGame.id);

      // Make the initial game usable before leaving onboarding. The remaining
      // games retain the same one-at-a-time filesystem worker in the backend.
      const firstResult = await commands.reconcileOnboardingIndexingGame(
        currentSessionId,
        firstGame.id,
      );
      if (!isAppliedReconcileStatus(firstResult.status)) {
        throw new Error(t('onboarding:indexing.first_game_not_ready', { game: firstGame.name }));
      }

      // The dashboard owns the rest of the user-visible lifecycle. Clearing
      // this reference avoids cancelling the backend worker during navigation.
      indexingInFlightRef.current = false;
      indexingGameIdRef.current = null;
      indexingSessionRef.current = null;
      setIsActivatingFirstGame(true);
      await onComplete(games, async () => {
        if (backgroundGames.length === 0) return;
        await commands.continueOnboardingIndexingInBackground(
          currentSessionId,
          backgroundGames.map((game) => game.id),
        );
        handedOffToBackground = true;
      });
    } catch (err) {
      // The first game must be usable before the dashboard can open.
      setError(formatAppError(err));
      setIsIndexing(false);
      setIsActivatingFirstGame(false);
    } finally {
      stopDiskProgress();
      indexingInFlightRef.current = false;
      indexingGameIdRef.current = null;
      setSnapshotProgress(null);
      setIsActivatingFirstGame(false);
      const activeSessionId = sessionId ?? indexingSessionRef.current;
      indexingSessionRef.current = null;
      if (activeSessionId && !handedOffToBackground) {
        try {
          await commands.cancelOnboardingIndexing(activeSessionId);
        } catch (cancelError) {
          console.warn('[onboarding] failed to cancel indexing session:', cancelError);
        }
      }
    }
  };

  return {
    isIndexing,
    isActivatingFirstGame,
    snapshotProgress,
    diskProgress,
    handleFinalize,
  };
}
