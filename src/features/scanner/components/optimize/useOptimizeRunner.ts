import { useCallback, useEffect, useRef, useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import { commands } from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import {
  buildPreviewOptimizeConfig,
  usePreviewOptimizerProgress,
} from '@/shared/lib/hooks/usePreviewOptimizerProgress';
import { publishQueryInvalidations, publishQueryScopes } from '@/shared/lib/queryRefresh';
import { formatBytes } from '@/shared/lib/utils/formatters';
import { toast } from '@/shared/ui/toast';
import {
  buildExecutionOrder,
  countActionableOptimizeItems,
  DEFAULT_PREVIEW_MAX_DIM,
  DEFAULT_TEXTURE_MAX_DIM,
  filterInternalAssetGroups,
  type OptimizeScanResults,
  type OptimizeSelection,
  type OptimizeTaskKey,
} from './optimizeModel';

interface RunProgress {
  step: number;
  total: number;
  task: OptimizeTaskKey;
}

interface UseOptimizeRunnerParams {
  gameId: string;
  modPath: string;
  safeModeActive: boolean;
}

type TaskOutcome = { line: string; mutated: boolean; cancelled: boolean; completed?: number };

export function useOptimizeRunner({ gameId, modPath, safeModeActive }: UseOptimizeRunnerParams) {
  const { t } = useTranslation(['scanner']);
  const queryClient = useQueryClient();

  const [selection, setSelection] = useState<OptimizeSelection>({
    textures: true,
    internal: true,
    previews: true,
  });
  const [textureMaxDim, setTextureMaxDim] = useState(DEFAULT_TEXTURE_MAX_DIM);
  const [createTextureBackup, setCreateTextureBackup] = useState(true);
  const [generateMips, setGenerateMips] = useState(true);
  const [allowLarger, setAllowLarger] = useState(false);
  const [skipLinearMaps, setSkipLinearMaps] = useState(true);
  const [encodeBc7Diffuse, setEncodeBc7Diffuse] = useState(false);

  const [previewMaxDim, setPreviewMaxDim] = useState(DEFAULT_PREVIEW_MAX_DIM);
  const [deletePreviewOriginals, setDeletePreviewOriginals] = useState(false);
  const [reoptimizePreviews, setReoptimizePreviews] = useState(false);

  const [scanResults, setScanResults] = useState<OptimizeScanResults | null>(null);
  const [resultLines, setResultLines] = useState<string[]>([]);
  const [isScanning, setIsScanning] = useState(false);
  const [isRunning, setIsRunning] = useState(false);
  const [isRestoring, setIsRestoring] = useState(false);
  const [runProgress, setRunProgress] = useState<RunProgress | null>(null);

  const textureJobIdRef = useRef<string | null>(null);
  const cancelRequestedRef = useRef(false);
  const isRunningRef = useRef(false);
  const runProgressRef = useRef<RunProgress | null>(null);
  const contextGenerationRef = useRef(0);
  const { progress: previewProgress, setProgress: setPreviewProgress } =
    usePreviewOptimizerProgress(gameId);

  useEffect(() => {
    runProgressRef.current = runProgress;
  }, [runProgress]);

  useEffect(() => {
    // Scans started for the previous game/mod must not repopulate this context.
    contextGenerationRef.current += 1;
    setScanResults(null);
    setResultLines([]);
    setRunProgress(null);
    setIsScanning(false);
    setIsRestoring(false);
    setPreviewProgress(null);
  }, [gameId, modPath, setPreviewProgress]);

  const previewCfg = useCallback(
    () =>
      buildPreviewOptimizeConfig({
        gameId,
        maxDimension: previewMaxDim,
        reoptimize: reoptimizePreviews,
        deleteOriginals: deletePreviewOriginals,
      }),
    [deletePreviewOriginals, gameId, previewMaxDim, reoptimizePreviews],
  );

  const invalidateAfterOptimize = useCallback(
    async (flags: Record<OptimizeTaskKey, boolean>) => {
      const scopes = new Set<
        'workspaceViewModel' | 'folderStructure' | 'previewDetails' | 'dedupAll'
      >();
      if (flags.textures || flags.internal) {
        scopes.add('workspaceViewModel');
        scopes.add('folderStructure');
        scopes.add('dedupAll');
      }
      if (flags.previews) {
        scopes.add('workspaceViewModel');
        scopes.add('folderStructure');
        scopes.add('previewDetails');
        await publishQueryInvalidations(queryClient, [['previewImages']], 'active');
      }
      if (scopes.size > 0) await publishQueryScopes(queryClient, [...scopes], 'active');
    },
    [queryClient],
  );

  const scanTaskPatch = useCallback(
    async (task: OptimizeTaskKey): Promise<Partial<OptimizeScanResults> & { error?: string }> => {
      try {
        if (task === 'textures') {
          return {
            textures: await commands.textureToolsPreviewBatch(gameId, modPath, textureMaxDim),
          };
        }
        if (task === 'internal') {
          return { internal: await commands.dupScanInternalAssets(gameId) };
        }
        return { previews: await commands.previewOptimizePlan(previewCfg()) };
      } catch (err) {
        return { error: formatAppError(err) };
      }
    },
    [gameId, modPath, previewCfg, textureMaxDim],
  );

  const handleScan = useCallback(async () => {
    const tasks = (['textures', 'internal', 'previews'] as const).filter((k) => selection[k]);
    if (tasks.length === 0) {
      toast.info(t('scanner:optimizer.optimize.empty_selection'));
      return;
    }
    setIsScanning(true);
    setResultLines([]);
    const generation = contextGenerationRef.current;
    const next: OptimizeScanResults = { errors: {} };
    try {
      const outcomes = await Promise.all(
        tasks.map(async (task) => ({ task, patch: await scanTaskPatch(task) })),
      );
      if (generation !== contextGenerationRef.current) return;
      for (const { task, patch } of outcomes) {
        if (patch.error) next.errors[task] = patch.error;
        else Object.assign(next, patch);
      }
      setScanResults(next);
    } finally {
      if (generation === contextGenerationRef.current) setIsScanning(false);
    }
  }, [scanTaskPatch, selection, t]);

  const scanSingleTask = useCallback(
    async (task: OptimizeTaskKey) => {
      setIsScanning(true);
      const generation = contextGenerationRef.current;
      try {
        const patch = await scanTaskPatch(task);
        if (generation !== contextGenerationRef.current) return;
        setScanResults((prev) => ({
          ...(prev ?? { errors: {} }),
          ...(patch.error ? {} : patch),
          errors: { ...(prev?.errors ?? {}), [task]: patch.error },
        }));
      } finally {
        if (generation === contextGenerationRef.current) setIsScanning(false);
      }
    },
    [scanTaskPatch],
  );

  const runTask = useCallback(
    async (
      task: OptimizeTaskKey,
      results: OptimizeScanResults,
      rescanInternalAfterTextures: boolean,
      onMutated?: (mutatedTask: OptimizeTaskKey) => void,
    ): Promise<TaskOutcome | null> => {
      if (task === 'textures' && results.textures) {
        const jobId = `tex-${crypto.randomUUID()}`;
        textureJobIdRef.current = jobId;
        const tex = await commands.textureToolsExecuteBatch(
          gameId,
          jobId,
          modPath,
          results.textures.entries,
          {
            create_backup: createTextureBackup,
            allow_larger_output: allowLarger,
            generate_mipmaps: generateMips,
            skip_linear_maps: skipLinearMaps,
            encode_bc7_diffuse: encodeBc7Diffuse,
          },
        );
        textureJobIdRef.current = null;
        return {
          completed: tex.completed,
          mutated: tex.completed > 0,
          cancelled: tex.cancelled,
          line: t('scanner:optimizer.optimize.textures.result_summary', {
            completed: tex.completed,
            skipped: tex.skipped,
            failed: tex.failed,
          }),
        };
      }
      if (task === 'internal' && (rescanInternalAfterTextures || results.internal)) {
        // Re-scan after shrinking DDS so newly identical shrunk files are linked cleanly.
        const latestGroups = rescanInternalAfterTextures
          ? await commands.dupScanInternalAssets(gameId)
          : (results.internal ?? []);
        const { eligibleGroups } = filterInternalAssetGroups(latestGroups, safeModeActive);
        let linkedGroups = 0;
        let savedBytes = 0;
        let cancelled = false;
        for (const group of eligibleGroups) {
          if (cancelRequestedRef.current) {
            cancelled = true;
            break;
          }
          await commands.dupHardlinkInternalAsset(gameId, group.keeperPath, group.duplicatePaths);
          onMutated?.('internal');
          linkedGroups += 1;
          savedBytes += group.wastedBytes;
        }
        return {
          mutated: linkedGroups > 0,
          cancelled,
          line: t('scanner:optimizer.optimize.internal.result_summary', {
            groups: linkedGroups,
            size: formatBytes(savedBytes),
          }),
        };
      }
      if (task === 'previews' && results.previews) {
        const prevRes = await commands.previewOptimizeRun(previewCfg());
        return {
          mutated: prevRes.optimized > 0,
          cancelled: prevRes.cancelled,
          line: t('scanner:optimizer.optimize.previews.result_summary', {
            optimized: prevRes.optimized,
            skipped: prevRes.skipped,
            saved: formatBytes(Math.max(0, prevRes.bytes_before - prevRes.bytes_after)),
          }),
        };
      }
      return null;
    },
    [
      allowLarger,
      createTextureBackup,
      encodeBc7Diffuse,
      gameId,
      generateMips,
      modPath,
      previewCfg,
      safeModeActive,
      skipLinearMaps,
      t,
    ],
  );

  const executeTasks = useCallback(
    async (steps: OptimizeTaskKey[], clearAll: boolean) => {
      if (!scanResults || steps.length === 0 || isRunningRef.current) return;
      const generation = contextGenerationRef.current;
      const isSameContext = () => contextGenerationRef.current === generation;
      isRunningRef.current = true;
      setIsRunning(true);
      cancelRequestedRef.current = false;
      if (clearAll) setResultLines([]);
      const lines: string[] = [];
      const mutated: Record<OptimizeTaskKey, boolean> = {
        textures: false,
        internal: false,
        previews: false,
      };
      const markMutated = (mutatedTask: OptimizeTaskKey) => {
        mutated[mutatedTask] = true;
      };
      let textureCompleted = 0;
      let cancelled = false;
      try {
        for (let i = 0; i < steps.length; i += 1) {
          if (cancelRequestedRef.current || !isSameContext()) {
            cancelled = true;
            break;
          }
          const task = steps[i]!;
          setRunProgress({ step: i + 1, total: steps.length, task });
          const outcome = await runTask(
            task,
            scanResults,
            task === 'internal' && textureCompleted > 0,
            markMutated,
          );
          if (!isSameContext()) return;
          if (!outcome) continue;
          if (task === 'textures') textureCompleted = outcome.completed ?? 0;
          if (outcome.mutated) mutated[task] = true;
          cancelled = outcome.cancelled;
          lines.push(outcome.line);
          if (!clearAll) {
            setScanResults((prev) => (prev ? { ...prev, [task]: undefined } : prev));
          }
          if (cancelled) break;
        }
        if (!isSameContext()) return;
        setResultLines(lines);
        if (clearAll) setScanResults(null);
        if (cancelled) toast.info(t('scanner:optimizer.optimize.cancelled_summary'));
        else toast.success(t('scanner:optimizer.optimize.done_summary'));
      } catch (err) {
        if (!isSameContext()) return;
        if (clearAll) setResultLines(lines);
        toast.error(t('scanner:optimizer.optimize.failed_summary', { error: formatAppError(err) }));
      } finally {
        // Files may already be changed when a later step throws, so caches refresh either way.
        if (isSameContext() && (mutated.textures || mutated.internal || mutated.previews)) {
          await invalidateAfterOptimize(mutated).catch((error: unknown) => {
            if (isSameContext()) {
              toast.error(formatAppError(error));
            }
          });
        }
        textureJobIdRef.current = null;
        isRunningRef.current = false;
        if (isSameContext()) {
          setIsRunning(false);
          setRunProgress(null);
          setPreviewProgress(null);
        }
      }
    },
    [invalidateAfterOptimize, runTask, scanResults, setPreviewProgress, t],
  );

  const handleExecute = useCallback(() => {
    if (!scanResults) return Promise.resolve();
    return executeTasks(
      buildExecutionOrder(selection, scanResults, safeModeActive, skipLinearMaps),
      true,
    );
  }, [executeTasks, safeModeActive, scanResults, selection, skipLinearMaps]);

  const executeSingleTask = useCallback(
    (task: OptimizeTaskKey) => executeTasks([task], false),
    [executeTasks],
  );

  const handleCancel = useCallback(async () => {
    cancelRequestedRef.current = true;
    const activeTask = runProgressRef.current?.task;
    try {
      if (activeTask === 'textures' && textureJobIdRef.current) {
        await commands.textureToolsCancelBatch(textureJobIdRef.current);
      } else if (activeTask === 'previews') {
        await commands.previewOptimizeCancel();
      }
    } catch (err) {
      toast.error(formatAppError(err));
    }
  }, []);

  const handleRestoreTextureBackups = useCallback(async () => {
    const generation = contextGenerationRef.current;
    const isSameContext = () => contextGenerationRef.current === generation;
    setIsRestoring(true);
    try {
      const count = await commands.textureToolsRestoreBackups(gameId, modPath);
      if (!isSameContext()) return;
      toast.success(t('scanner:optimizer.optimize.textures.restored_summary', { count }));
      await invalidateAfterOptimize({ textures: true, internal: false, previews: false });
    } catch (err) {
      if (isSameContext()) {
        toast.error(formatAppError(err));
      }
    } finally {
      if (isSameContext()) {
        setIsRestoring(false);
      }
    }
  }, [gameId, invalidateAfterOptimize, modPath, t]);

  const executionSteps = scanResults
    ? buildExecutionOrder(selection, scanResults, safeModeActive, skipLinearMaps)
    : [];
  const actionableCount = scanResults
    ? countActionableOptimizeItems(selection, scanResults, safeModeActive, skipLinearMaps)
    : 0;
  const anySelected = selection.textures || selection.internal || selection.previews;
  const hasScanErrors = Boolean(scanResults && Object.keys(scanResults.errors).length > 0);

  return {
    selection,
    setSelection,
    textureMaxDim,
    setTextureMaxDim,
    createTextureBackup,
    setCreateTextureBackup,
    generateMips,
    setGenerateMips,
    allowLarger,
    setAllowLarger,
    skipLinearMaps,
    setSkipLinearMaps,
    encodeBc7Diffuse,
    setEncodeBc7Diffuse,
    previewMaxDim,
    setPreviewMaxDim,
    deletePreviewOriginals,
    setDeletePreviewOriginals,
    reoptimizePreviews,
    setReoptimizePreviews,
    scanResults,
    resultLines,
    isScanning,
    isRunning,
    isRestoring,
    runProgress,
    previewProgress,
    executionSteps,
    actionableCount,
    anySelected,
    hasScanErrors,
    handleScan,
    handleExecute,
    handleCancel,
    scanSingleTask,
    executeSingleTask,
    handleRestoreTextureBackups,
  };
}
