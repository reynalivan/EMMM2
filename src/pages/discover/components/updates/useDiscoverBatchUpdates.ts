import { useEffect, useMemo, useRef, useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import { modUpdateKeys } from '@/entities/mod';
import {
  commands,
  type ModUpdateCheckDto,
  type UpdateCarryoverOptions,
} from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { publishQueryInvalidations, publishQueryScopes } from '@/shared/lib/queryRefresh';
import { toast } from '@/shared/ui/toast';
import { discoverKeys } from '../../hooks/useDiscoverData';

const INTER_UPDATE_PACING_MS = 350;

function parseRateLimitDelayMs(message: string): number {
  if (!/429|rate.?limit/i.test(message)) return 0;
  const match = /retry in (\d+)s/i.exec(message);
  if (match) {
    const secs = Math.min(30, Math.max(2, Number(match[1])));
    return secs * 1000;
  }
  return 5_000;
}

function waitMs(ms: number): Promise<void> {
  return new Promise((resolve) => {
    window.setTimeout(resolve, ms);
  });
}

type BatchItemStatus = 'pending' | 'updating' | 'done' | 'failed';

export interface BatchItemState {
  modId: string;
  modName: string;
  localVersion: string | null;
  remoteVersion: string | null;
  status: BatchItemStatus;
  error?: string;
}

interface UseDiscoverBatchUpdatesOptions {
  gameId: string;
  isOffline: boolean;
  visibleUpdates: ModUpdateCheckDto[];
  carryover: UpdateCarryoverOptions;
}

export function useDiscoverBatchUpdates({
  gameId,
  isOffline,
  visibleUpdates,
  carryover,
}: UseDiscoverBatchUpdatesOptions) {
  const { t } = useTranslation('discover');
  const queryClient = useQueryClient();

  const [confirmUpdateAll, setConfirmUpdateAll] = useState(false);
  const [isRunningBatch, setIsRunningBatch] = useState(false);
  const [stopRequested, setStopRequested] = useState(false);
  const [batchStates, setBatchStates] = useState<Record<string, BatchItemState>>({});
  const [selectedFileIds, setSelectedFileIds] = useState<Record<string, number>>({});
  const [batchProgress, setBatchProgress] = useState<{ current: number; total: number } | null>(
    null,
  );
  const [retryingId, setRetryingId] = useState<string | null>(null);
  const batchSessionRef = useRef(0);
  const stopRequestedRef = useRef(false);

  useEffect(() => {
    batchSessionRef.current += 1;
    stopRequestedRef.current = true;
    setConfirmUpdateAll(false);
    setIsRunningBatch(false);
    setStopRequested(false);
    setBatchStates({});
    setSelectedFileIds({});
    setBatchProgress(null);
    setRetryingId(null);
    return () => {
      batchSessionRef.current += 1;
      stopRequestedRef.current = true;
    };
  }, [gameId]);

  const failedItems = useMemo(() => {
    const map = new Map<
      string,
      { modId: string; modName: string; error: string; remoteVersion: string | null }
    >();
    for (const state of Object.values(batchStates)) {
      if (state.status === 'failed') {
        map.set(state.modId, {
          modId: state.modId,
          modName: state.modName,
          error: state.error || t('errors.offline'),
          remoteVersion: state.remoteVersion,
        });
      }
    }
    for (const item of visibleUpdates) {
      if (item.status === 'error' && !map.has(item.mod_id) && item.last_error) {
        map.set(item.mod_id, {
          modId: item.mod_id,
          modName: item.mod_name,
          error: item.last_error,
          remoteVersion: item.remote_version,
        });
      }
    }
    return Array.from(map.values());
  }, [batchStates, visibleUpdates, t]);

  const refreshAfterUpdate = () => {
    void publishQueryInvalidations(
      queryClient,
      [modUpdateKeys.game(gameId), ['discover-mod-backups', gameId], discoverKeys.knownIds(gameId)],
      'active',
    );
    void publishQueryScopes(queryClient, [
      'workspaceViewModel',
      'folderStructure',
      'previewDetails',
      'thumbnails',
    ]);
  };

  const getChosenFileId = (modId: string): number | null => {
    const chosen = selectedFileIds[modId];
    return typeof chosen === 'number' && chosen > 0 ? chosen : null;
  };

  const requestStop = () => {
    stopRequestedRef.current = true;
    setStopRequested(true);
  };

  const runSequentialUpdates = async (targets: ModUpdateCheckDto[]) => {
    if (targets.length === 0 || isRunningBatch || isOffline) return;
    const session = batchSessionRef.current;
    stopRequestedRef.current = false;
    setStopRequested(false);
    setConfirmUpdateAll(false);
    setIsRunningBatch(true);
    setBatchProgress({ current: 0, total: targets.length });

    const initial: Record<string, BatchItemState> = {};
    for (const item of targets) {
      initial[item.mod_id] = {
        modId: item.mod_id,
        modName: item.mod_name,
        localVersion: item.local_version,
        remoteVersion: item.remote_version,
        status: 'pending',
      };
    }
    setBatchStates((prev) => ({ ...prev, ...initial }));

    let succeeded = 0;
    let failed = 0;
    let stoppedEarly = false;
    let skippedIniConflictsTotal = 0;

    for (let i = 0; i < targets.length; i += 1) {
      if (batchSessionRef.current !== session) return;
      if (stopRequestedRef.current) {
        stoppedEarly = true;
        break;
      }
      const entry = targets[i];
      const chosenFileId = getChosenFileId(entry.mod_id);
      setBatchProgress({ current: i + 1, total: targets.length });
      setBatchStates((prev) => ({
        ...prev,
        [entry.mod_id]: {
          ...(prev[entry.mod_id] ?? initial[entry.mod_id]),
          status: 'updating',
          error: undefined,
        },
      }));

      let itemCooldownMs = 0;
      try {
        const updateResult = await commands.discoverUpdateMod(
          gameId,
          entry.mod_id,
          chosenFileId,
          carryover,
        );
        if (batchSessionRef.current !== session) return;
        succeeded += 1;
        skippedIniConflictsTotal += updateResult?.carryover?.skipped_ini_conflicts?.length ?? 0;
        setBatchStates((prev) => ({
          ...prev,
          [entry.mod_id]: {
            ...(prev[entry.mod_id] ?? initial[entry.mod_id]),
            status: 'done',
            error: undefined,
          },
        }));
      } catch (err) {
        if (batchSessionRef.current !== session) return;
        failed += 1;
        const msg = formatAppError(err);
        itemCooldownMs = parseRateLimitDelayMs(msg);
        setBatchStates((prev) => ({
          ...prev,
          [entry.mod_id]: {
            ...(prev[entry.mod_id] ?? initial[entry.mod_id]),
            status: 'failed',
            error: msg,
          },
        }));
      }

      if (stopRequestedRef.current) {
        stoppedEarly = true;
        break;
      }
      if (i + 1 < targets.length) {
        await waitMs(Math.max(INTER_UPDATE_PACING_MS, itemCooldownMs));
        if (batchSessionRef.current !== session) return;
        if (stopRequestedRef.current) {
          stoppedEarly = true;
          break;
        }
      }
    }

    if (batchSessionRef.current !== session) return;
    if (stoppedEarly) {
      setBatchStates((prev) => {
        const next = { ...prev };
        for (const [id, st] of Object.entries(next)) {
          if (st.status === 'pending') delete next[id];
        }
        return next;
      });
    }
    stopRequestedRef.current = false;
    setStopRequested(false);
    setIsRunningBatch(false);
    setBatchProgress(null);
    refreshAfterUpdate();

    if (stoppedEarly) {
      toast.info(t('updates.stopped_toast', { succeeded, failed }));
      return;
    }

    if (failed === 0) {
      if (skippedIniConflictsTotal > 0) {
        toast.warning(
          t('updates.completed_carryover_conflicts_toast', {
            count: skippedIniConflictsTotal,
            defaultValue: `Updated cleanly; ${skippedIniConflictsTotal} INI keybind conflict(s) were skipped.`,
          }),
        );
      }
      toast.success(t('updates.completed_toast', { succeeded }));
    } else {
      toast.error(t('updates.partial_toast', { succeeded, failed }));
    }
  };

  const handleSingleUpdateOrRetry = async (modId: string, modName: string) => {
    if (isRunningBatch || retryingId || isOffline) return;
    const session = batchSessionRef.current;
    const chosenFileId = getChosenFileId(modId);
    setRetryingId(modId);
    setBatchStates((prev) => ({
      ...prev,
      [modId]: {
        modId,
        modName,
        localVersion: prev[modId]?.localVersion ?? null,
        remoteVersion: prev[modId]?.remoteVersion ?? null,
        status: 'updating',
        error: undefined,
      },
    }));

    try {
      const updateResult = await commands.discoverUpdateMod(gameId, modId, chosenFileId, carryover);
      if (batchSessionRef.current !== session) return;
      setBatchStates((prev) => ({
        ...prev,
        [modId]: { ...prev[modId], status: 'done', error: undefined },
      }));
      const conflicts = updateResult?.carryover?.skipped_ini_conflicts?.length ?? 0;
      if (conflicts > 0) {
        toast.warning(
          t('updates.completed_carryover_conflicts_toast', {
            count: conflicts,
            defaultValue: `Updated cleanly; ${conflicts} INI keybind conflict(s) were skipped.`,
          }),
        );
      } else {
        toast.success(
          t('updates.completed_carryover_toast', {
            succeeded: 1,
            keybinds: updateResult?.carryover?.carried_ini_keybinds ?? 0,
            defaultValue: `Updated cleanly (${updateResult?.carryover?.carried_ini_keybinds ?? 0} INI keybind(s) carried).`,
          }),
        );
      }
    } catch (err) {
      if (batchSessionRef.current !== session) return;
      const msg = formatAppError(err);
      setBatchStates((prev) => ({
        ...prev,
        [modId]: { ...prev[modId], status: 'failed', error: msg },
      }));
      toast.error(msg);
    } finally {
      if (batchSessionRef.current === session) {
        setRetryingId(null);
        refreshAfterUpdate();
      }
    }
  };

  const handleRetryAllFailed = () => {
    const failedIds = new Set(failedItems.map((f) => f.modId));
    const retryTargets = visibleUpdates.filter((u) => failedIds.has(u.mod_id));
    if (retryTargets.length > 0) {
      void runSequentialUpdates(retryTargets);
    }
  };

  return {
    confirmUpdateAll,
    setConfirmUpdateAll,
    isRunningBatch,
    stopRequested,
    batchStates,
    selectedFileIds,
    setSelectedFileIds,
    batchProgress,
    retryingId,
    failedItems,
    requestStop,
    runSequentialUpdates,
    handleSingleUpdateOrRetry,
    handleRetryAllFailed,
  };
}
