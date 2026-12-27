import { listen } from '@tauri-apps/api/event';
import { useEffect, useMemo, useSyncExternalStore } from 'react';
import { isDemoMode } from '@/shared/lib/appMode';
import {
  commands,
  type OnboardingIndexingBackgroundGameStatus,
  type OnboardingIndexingBackgroundStatus,
  type OnboardingIndexingSnapshotProgress,
} from '@/shared/api/tauri/bindings';

export interface BackgroundIndexingStatusState {
  isLoaded: boolean;
  loadError: boolean;
  sessions: OnboardingIndexingBackgroundStatus[];
  gamesById: ReadonlyMap<string, OnboardingIndexingBackgroundGameStatus>;
  snapshotProgressByGame: ReadonlyMap<string, OnboardingIndexingSnapshotProgress>;
  refresh: () => Promise<void>;
}

const SNAPSHOT_PHASE_ORDER: Record<OnboardingIndexingSnapshotProgress['phase'], number> = {
  Metadata: 0,
  Classifying: 1,
  Ready: 2,
  Rechecking: 3,
};

function snapshotKey(sessionId: string, gameId: string): string {
  return JSON.stringify([sessionId, gameId]);
}

interface SharedIndexingSnapshot {
  sessions: OnboardingIndexingBackgroundStatus[];
  snapshotProgressBySession: Map<string, OnboardingIndexingSnapshotProgress>;
  isLoaded: boolean;
  loadError: boolean;
}

const listeners = new Set<() => void>();
let subscriberCount = 0;
let eventSequence = 0;
let refreshSequence = 0;
const latestEvents = new Map<
  string,
  { sequence: number; status: OnboardingIndexingBackgroundStatus }
>();
let activeSubscriptionEpoch = 0;
let unlistenStatus: (() => void) | undefined;
let unlistenProgress: (() => void) | undefined;

let snapshot: SharedIndexingSnapshot = {
  sessions: [],
  snapshotProgressBySession: new Map(),
  isLoaded: false,
  loadError: false,
};

function emitChange(): void {
  for (const listener of listeners) {
    listener();
  }
}

function setSnapshot(updater: (prev: SharedIndexingSnapshot) => SharedIndexingSnapshot): void {
  const next = updater(snapshot);
  if (next !== snapshot) {
    snapshot = next;
    emitChange();
  }
}

async function refreshSharedStatus(): Promise<void> {
  const currentRefresh = ++refreshSequence;
  const eventSequenceAtStart = eventSequence;
  try {
    const statuses: OnboardingIndexingBackgroundStatus[] = isDemoMode
      ? []
      : await commands.getOnboardingIndexingBackgroundStatus();
    if (subscriberCount === 0 || currentRefresh !== refreshSequence) return;
    const sessionsById = new Map(
      (Array.isArray(statuses) ? statuses : []).map((status) => [status.session_id, status]),
    );
    for (const [sessionId, { sequence, status }] of latestEvents) {
      if (sequence > eventSequenceAtStart) {
        sessionsById.set(sessionId, status);
      } else {
        latestEvents.delete(sessionId);
      }
    }
    setSnapshot((prev) => ({
      ...prev,
      sessions: [...sessionsById.values()],
      loadError: false,
      isLoaded: true,
    }));
  } catch {
    if (subscriberCount === 0 || currentRefresh !== refreshSequence) return;
    setSnapshot((prev) => ({
      ...prev,
      loadError: true,
      isLoaded: true,
    }));
  }
}

function startSharedListeners(): void {
  const epoch = ++activeSubscriptionEpoch;
  if (isDemoMode) {
    void refreshSharedStatus();
    return;
  }

  void listen<OnboardingIndexingSnapshotProgress>(
    'onboarding_indexing:snapshot_progress',
    ({ payload }) => {
      if (epoch !== activeSubscriptionEpoch) return;
      setSnapshot((prev) => {
        const key = snapshotKey(payload.session_id, payload.game_id);
        const previous = prev.snapshotProgressBySession.get(key);
        if (previous) {
          if (SNAPSHOT_PHASE_ORDER[payload.phase] < SNAPSHOT_PHASE_ORDER[previous.phase]) {
            return prev;
          }
          if (payload.phase === previous.phase) {
            if (previous.elapsed_ms > payload.elapsed_ms) return prev;
            if (
              previous.elapsed_ms === payload.elapsed_ms &&
              previous.completed_roots > payload.completed_roots
            ) {
              return prev;
            }
          }
        }
        const nextMap = new Map(prev.snapshotProgressBySession);
        nextMap.set(key, payload);
        return { ...prev, snapshotProgressBySession: nextMap };
      });
    },
  )
    .then((stop) => {
      if (epoch === activeSubscriptionEpoch) unlistenProgress = stop;
      else stop();
    })
    .catch((error: unknown) => {
      if (epoch === activeSubscriptionEpoch) {
        console.error('Failed to subscribe to onboarding indexing progress', error);
      }
    });

  void listen<OnboardingIndexingBackgroundStatus>(
    'onboarding_indexing:background_status',
    ({ payload }) => {
      if (epoch !== activeSubscriptionEpoch) return;
      latestEvents.set(payload.session_id, {
        sequence: ++eventSequence,
        status: payload,
      });
      setSnapshot((prev) => {
        const existingIndex = prev.sessions.findIndex(
          (session) => session.session_id === payload.session_id,
        );
        const nextSessions =
          existingIndex === -1
            ? [...prev.sessions, payload]
            : prev.sessions.map((s, idx) => (idx === existingIndex ? payload : s));
        return {
          ...prev,
          sessions: nextSessions,
          loadError: false,
          isLoaded: true,
        };
      });
    },
  )
    .then((stop) => {
      if (epoch === activeSubscriptionEpoch) {
        unlistenStatus = stop;
        void refreshSharedStatus();
      } else {
        stop();
      }
    })
    .catch((error: unknown) => {
      if (epoch !== activeSubscriptionEpoch) return;
      console.error('Failed to subscribe to background indexing status', error);
      void refreshSharedStatus();
    });
}

function stopSharedListeners(): void {
  activeSubscriptionEpoch += 1;
  unlistenStatus?.();
  unlistenStatus = undefined;
  unlistenProgress?.();
  unlistenProgress = undefined;
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

function getSnapshot(): SharedIndexingSnapshot {
  return snapshot;
}

export function useBackgroundIndexingStatus(): BackgroundIndexingStatusState {
  const { sessions, snapshotProgressBySession, isLoaded, loadError } = useSyncExternalStore(
    subscribe,
    getSnapshot,
    getSnapshot,
  );

  useEffect(() => {
    subscriberCount += 1;
    if (subscriberCount === 1) {
      startSharedListeners();
    }
    return () => {
      subscriberCount = Math.max(0, subscriberCount - 1);
      if (subscriberCount === 0) {
        stopSharedListeners();
      }
    };
  }, []);

  const refresh = refreshSharedStatus;

  const gamesById = useMemo(() => {
    const games = new Map<string, OnboardingIndexingBackgroundGameStatus>();
    for (const session of sessions) {
      for (const game of session.games) {
        games.set(game.game_id, game);
      }
    }
    return games;
  }, [sessions]);

  const snapshotProgressByGame = useMemo(() => {
    const progress = new Map<string, OnboardingIndexingSnapshotProgress>();
    for (const session of sessions) {
      for (const game of session.games) {
        const snapshot = snapshotProgressBySession.get(
          snapshotKey(session.session_id, game.game_id),
        );
        if (snapshot) {
          progress.set(game.game_id, snapshot);
        } else {
          progress.delete(game.game_id);
        }
      }
    }
    return progress;
  }, [sessions, snapshotProgressBySession]);

  return { isLoaded, loadError, sessions, gamesById, snapshotProgressByGame, refresh };
}
