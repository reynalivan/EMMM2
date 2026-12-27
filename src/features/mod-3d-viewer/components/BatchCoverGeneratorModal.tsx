import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Camera, CheckCircle2, LoaderCircle, Play, Square, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { commands } from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { useTaskCenterStore } from '@/shared/model/taskCenterStore';
import { AppModal } from '@/shared/ui/components/ui/AppModal';
import { toast } from '@/shared/ui/toast';
import { decodeBase64ToBytes } from '../engine/bufferDecoder';
import { loadMod3dScene } from '../engine/loadMod3dScene';
import type { Mod3dScenePayload, WebGpuViewportHandle } from '../engine/webGpuEngineTypes';
import { DEFAULT_LIGHTING_CONFIG, loadPersistedLightingConfig } from '../model/lightingConfig';
import { resolveGameShaderProfileId } from '../model/shaderProfiles';
import { LiveMod3dViewport } from './LiveMod3dViewport';

export interface CoverModTarget {
  folderPath: string;
  name: string;
}

export interface BatchCoverGeneratorModalProps {
  open: boolean;
  gameId: string | null;
  gameType?: number | null;
  targets: CoverModTarget[];
  onClose: () => void;
  onCompleted?: (generatedCount: number) => void;
}

function waitForHandleReady(
  ref: { current: WebGpuViewportHandle | null },
  cancelRef: { current: boolean },
  timeoutMs = 5000,
): Promise<WebGpuViewportHandle> {
  return new Promise((resolve, reject) => {
    const start = Date.now();
    const tick = () => {
      if (cancelRef.current) {
        reject(new Error('Batch cover generation cancelled'));
        return;
      }
      if (ref.current) {
        resolve(ref.current);
        return;
      }
      if (Date.now() - start >= timeoutMs) {
        reject(new Error('3D viewport did not mount in time'));
        return;
      }
      window.setTimeout(tick, 40);
    };
    tick();
  });
}

const TASK_ID = 'batch-3d-cover-generator';

export function BatchCoverGeneratorModal({
  open,
  gameId,
  gameType,
  targets,
  onClose,
  onCompleted,
}: BatchCoverGeneratorModalProps) {
  const { t } = useTranslation(['common']);
  const upsertTask = useTaskCenterStore((state) => state.upsertTask);
  const updateTask = useTaskCenterStore((state) => state.updateTask);

  const [scanning, setScanning] = useState(false);
  const [missingMods, setMissingMods] = useState<CoverModTarget[]>([]);
  const [running, setRunning] = useState(false);
  const [activeScene, setActiveScene] = useState<{
    mod: CoverModTarget;
    payload: Mod3dScenePayload;
  } | null>(null);
  const [doneCount, setDoneCount] = useState(0);
  const [failCount, setFailCount] = useState(0);
  const [currentIndex, setCurrentIndex] = useState(0);
  const [lastLog, setLastLog] = useState('');
  const [overwriteAll, setOverwriteAll] = useState(false);
  const [framingMode, setFramingMode] = useState<'full' | 'portrait'>(() => {
    try {
      return window.localStorage.getItem('emmm_batch_cover_framing') === 'portrait'
        ? 'portrait'
        : 'full';
    } catch {
      return 'full';
    }
  });

  const handleRef = useRef<WebGpuViewportHandle | null>(null);
  const cancelRef = useRef(false);
  const sceneCommitResolveRef = useRef<(() => void) | null>(null);

  const lightingConfig = useMemo(
    () => (open ? loadPersistedLightingConfig(gameId) : DEFAULT_LIGHTING_CONFIG),
    [gameId, open],
  );

  const handleViewportHandle = useCallback((handle: WebGpuViewportHandle | null) => {
    handleRef.current = handle;
  }, []);

  useEffect(() => {
    sceneCommitResolveRef.current?.();
    sceneCommitResolveRef.current = null;
  }, [activeScene]);

  useEffect(() => {
    if (!open || !gameId) return;
    let disposed = false;

    const scanMissing = async () => {
      setScanning(true);
      setDoneCount(0);
      setFailCount(0);
      setCurrentIndex(0);
      setLastLog('');
      setActiveScene(null);
      try {
        if (overwriteAll) {
          if (!disposed) setMissingMods(targets);
          return;
        }
        const missing: CoverModTarget[] = [];
        const chunkSize = 24;
        for (let i = 0; i < targets.length; i += chunkSize) {
          const chunk = targets.slice(i, i + chunkSize);
          const thumbs = await commands.getModThumbnails(
            gameId,
            chunk.map((item) => item.folderPath),
          );
          if (disposed) return;
          thumbs.forEach((thumb, idx) => {
            if (!thumb) missing.push(chunk[idx]);
          });
        }
        if (!disposed) setMissingMods(missing);
      } catch (err) {
        if (!disposed) {
          toast.error(formatAppError(err));
          setMissingMods(targets);
        }
      } finally {
        if (!disposed) setScanning(false);
      }
    };

    void scanMissing();
    return () => {
      disposed = true;
    };
  }, [open, gameId, targets, overwriteAll]);

  // Cancel cleanly if modal unmounts while running.
  useEffect(() => {
    return () => {
      cancelRef.current = true;
      sceneCommitResolveRef.current?.();
      sceneCommitResolveRef.current = null;
    };
  }, []);

  const stopBatch = useCallback(() => {
    cancelRef.current = true;
    sceneCommitResolveRef.current?.();
    sceneCommitResolveRef.current = null;
  }, []);

  const runBatch = async () => {
    if (!gameId || missingMods.length === 0 || running) return;
    cancelRef.current = false;
    setRunning(true);
    setDoneCount(0);
    setFailCount(0);
    setCurrentIndex(0);

    const profileId = resolveGameShaderProfileId(gameType ?? null);
    let succeeded = 0;
    let failed = 0;

    upsertTask({
      id: TASK_ID,
      kind: 'cover-gen',
      label: 'Generating mod covers',
      status: 'running',
      detail: `0 / ${missingMods.length}`,
      progressCurrent: 0,
      progressTotal: missingMods.length,
      cancellable: true,
      onCancel: () => {
        cancelRef.current = true;
      },
    });

    for (let i = 0; i < missingMods.length; i += 1) {
      if (cancelRef.current) break;
      const target = missingMods[i];
      setCurrentIndex(i + 1);
      setLastLog(`Checking ${target.name}…`);
      updateTask(TASK_ID, {
        detail: target.name,
        progressCurrent: i,
        progressTotal: missingMods.length,
      });

      try {
        // Load scene explicitly before mounting the viewport to avoid capturing stale frames.
        const loaded = await loadMod3dScene(
          gameId,
          target.folderPath,
          target.name,
          null,
          profileId,
          1024,
        );
        if (cancelRef.current) break;

        if (!loaded.payload.meshes || loaded.payload.meshes.length === 0) {
          failed += 1;
          setFailCount(failed);
          setLastLog(`Skipped ${target.name} (no 3D model available).`);
          continue;
        }

        const commitPromise = new Promise<void>((resolve) => {
          sceneCommitResolveRef.current = resolve;
        });
        setActiveScene({ mod: target, payload: loaded.payload });
        await commitPromise;
        if (cancelRef.current) break;

        const handle = await waitForHandleReady(handleRef, cancelRef);
        if (cancelRef.current) break;

        await handle.waitUntilReady();
        if (framingMode === 'portrait') {
          handle.fitToVisible();
          handle.setCameraPreset('portrait');
        } else {
          handle.setCameraPreset('front');
          handle.fitToVisible();
        }
        // Wait two animation frames so the fitted front/portrait view renders before capture.
        await new Promise<void>((resolve) =>
          requestAnimationFrame(() => requestAnimationFrame(() => resolve())),
        );
        if (cancelRef.current) break;

        const base64 = await handle.captureSnapshotBase64();
        if (!base64) {
          throw new Error('Snapshot capture returned empty output');
        }
        const cleaned = base64.includes(',') ? (base64.split(',').pop() ?? '') : base64;
        const bytes = Array.from(decodeBase64ToBytes(cleaned));
        await commands.pasteThumbnail(gameId, target.folderPath, bytes);
        succeeded += 1;
        setDoneCount(succeeded);
        setLastLog(`Saved cover for ${target.name}`);
      } catch (err) {
        if (cancelRef.current) break;
        console.warn(`Batch cover generation failed for ${target.name}:`, err);
        failed += 1;
        setFailCount(failed);
        setLastLog(`Skipped ${target.name}: ${formatAppError(err)}`);
      }
    }

    const cancelled = cancelRef.current;
    setRunning(false);
    setActiveScene(null);
    handleRef.current = null;

    updateTask(TASK_ID, {
      status: cancelled ? 'cancelled' : failed > 0 && succeeded === 0 ? 'error' : 'done',
      detail: cancelled
        ? `Cancelled (${succeeded} saved, ${failed} skipped)`
        : `${succeeded} saved${failed > 0 ? `, ${failed} skipped` : ''}`,
      progressCurrent: succeeded + failed,
      progressTotal: missingMods.length,
      cancellable: false,
      onCancel: undefined,
    });

    if (cancelled) {
      toast.info(`Stopped — ${succeeded} cover${succeeded === 1 ? '' : 's'} saved.`);
    } else {
      toast.success(
        `Saved ${succeeded} cover${succeeded === 1 ? '' : 's'}${failed > 0 ? ` (${failed} skipped)` : ''}.`,
      );
    }
    onCompleted?.(succeeded);
  };

  if (!open) return null;

  const profileId = resolveGameShaderProfileId(gameType ?? null);
  const total = missingMods.length;
  const pct = total > 0 ? Math.min(100, Math.round((currentIndex / total) * 100)) : 0;

  return (
    <AppModal
      open={open}
      onClose={running ? () => undefined : onClose}
      title="Auto-Generate Mod Covers"
      size="wide"
    >
      <div className="space-y-4">
        <div className="flex flex-wrap items-center justify-between gap-2 text-xs text-base-content/70">
          <span>
            {scanning
              ? t('common:batch_cover.scanning', 'Checking which mods need covers…')
              : total === 0
                ? t('common:batch_cover.all_have_covers', 'All your mods already have covers.')
                : overwriteAll
                  ? t('common:batch_cover.ready_count_replace', { count: total })
                  : t('common:batch_cover.ready_count', { count: total })}
          </span>
          <div className="flex flex-wrap items-center gap-3">
            <div className="inline-flex items-center gap-1 rounded-lg border border-base-content/15 bg-base-200/60 p-0.5">
              <span className="px-1.5 text-[11px] opacity-70">
                {t('common:batch_cover.framing_label', 'Framing')}
              </span>
              {(['full', 'portrait'] as const).map((mode) => (
                <button
                  key={mode}
                  type="button"
                  disabled={running || scanning}
                  aria-pressed={framingMode === mode}
                  className={`btn btn-xs h-5 min-h-5 px-2 ${
                    framingMode === mode ? 'btn-primary shadow-sm' : 'btn-ghost'
                  }`}
                  onClick={() => {
                    setFramingMode(mode);
                    try {
                      window.localStorage.setItem('emmm_batch_cover_framing', mode);
                    } catch {
                      // Ignore storage quota / privacy mode errors.
                    }
                  }}
                >
                  {mode === 'portrait'
                    ? t('common:batch_cover.framing_portrait', 'Portrait (Head)')
                    : t('common:batch_cover.framing_full', 'Full Body')}
                </button>
              ))}
            </div>
            <label className="flex cursor-pointer items-center gap-2">
              <input
                type="checkbox"
                className="checkbox checkbox-xs"
                checked={overwriteAll}
                disabled={running || scanning}
                onChange={(event) => setOverwriteAll(event.target.checked)}
              />
              <span>{t('common:batch_cover.replace_existing', 'Replace existing covers')}</span>
            </label>
          </div>
        </div>

        <div className="grid gap-4 md:grid-cols-[260px_1fr]">
          <div className="relative aspect-[4/3] w-full overflow-hidden rounded-xl border border-base-content/15 bg-base-300/60">
            {activeScene && gameId ? (
              <LiveMod3dViewport
                gameId={gameId}
                folderPath={activeScene.mod.folderPath}
                title={activeScene.mod.name}
                thumbnailPath={null}
                profileId={profileId}
                config={lightingConfig}
                qualityTier="studio"
                maxTextureDim={2048}
                payloadOverride={activeScene.payload}
                isLoadingOverride={false}
                onViewportHandle={handleViewportHandle}
                className="h-full w-full"
              />
            ) : (
              <div className="flex h-full flex-col items-center justify-center gap-2 text-xs text-base-content/50">
                <Camera size={24} className="opacity-40" aria-hidden="true" />
                <span>{t('common:batch_cover.preview', 'Preview')}</span>
              </div>
            )}
          </div>

          <div className="flex flex-col justify-between gap-3">
            <div className="space-y-2">
              <div className="flex items-center justify-between text-xs font-medium">
                <span>
                  {running
                    ? t('common:batch_cover.processing', { current: currentIndex, total })
                    : doneCount > 0 || failCount > 0
                      ? t('common:batch_cover.finished', 'Finished')
                      : t('common:batch_cover.ready', 'Ready')}
                </span>
                <span className="tabular-nums text-base-content/60">{pct}%</span>
              </div>
              <progress className="progress progress-primary h-2 w-full" value={pct} max={100} />

              <div className="flex gap-3 text-xs text-base-content/70">
                <span className="inline-flex items-center gap-1">
                  <CheckCircle2 size={13} className="text-success" aria-hidden="true" />
                  {t('common:batch_cover.saved', 'Saved:')}{' '}
                  <strong className="tabular-nums">{doneCount}</strong>
                </span>
                <span>
                  {t('common:batch_cover.skipped', 'Skipped:')}{' '}
                  <strong className="tabular-nums">{failCount}</strong>
                </span>
              </div>

              {lastLog && (
                <p className="rounded-lg border border-base-content/10 bg-base-200/50 px-2.5 py-2 font-mono text-[11px] text-base-content/75">
                  {lastLog}
                </p>
              )}
            </div>

            <div className="flex items-center justify-end gap-2">
              {running ? (
                <button
                  type="button"
                  className="btn btn-warning btn-sm gap-1.5"
                  onClick={stopBatch}
                >
                  <Square size={13} aria-hidden="true" />
                  {t('common:batch_cover.stop', 'Stop')}
                </button>
              ) : (
                <>
                  <button type="button" className="btn btn-ghost btn-sm gap-1" onClick={onClose}>
                    <X size={13} aria-hidden="true" />
                    {t('common:actions.close', 'Close')}
                  </button>
                  <button
                    type="button"
                    className="btn btn-primary btn-sm gap-1.5"
                    disabled={scanning || total === 0}
                    onClick={() => void runBatch()}
                  >
                    {scanning ? (
                      <LoaderCircle size={13} className="animate-spin" aria-hidden="true" />
                    ) : (
                      <Play size={13} aria-hidden="true" />
                    )}
                    {t('common:batch_cover.generate', { count: total })}
                  </button>
                </>
              )}
            </div>
          </div>
        </div>
      </div>
    </AppModal>
  );
}
