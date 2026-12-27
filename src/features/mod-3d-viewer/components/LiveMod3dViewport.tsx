import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  AlertTriangle,
  CheckCircle2,
  ChevronDown,
  Download,
  Eye,
  HelpCircle,
  Loader2,
  MousePointerClick,
  RotateCcw,
  RotateCw,
  Square,
  Sun,
  Video,
  Waves,
} from 'lucide-react';
import { save as saveDialog } from '@tauri-apps/plugin-dialog';
import { useTranslation } from 'react-i18next';
import { commands } from '@/shared/api/tauri/bindings';
import { useDismissOnOutside } from '@/shared/hooks/useDismissOnOutside';
import { formatAppError } from '@/shared/lib/appError';
import { getFileUrl } from '@/shared/lib/utils';
import { toast } from '@/shared/ui/toast';
import {
  LIGHTING_PRESET_IDS,
  type LightingPresetId,
  type Mod3dLightingConfig,
} from '../model/lightingConfig';
import type { Mod3dShaderProfileId } from '../model/shaderProfiles';
import type { WebGpuViewportHandle } from '../engine/webGpuEngine';
import type {
  MeshGeometryOverride,
  Mod3dAnimationMode,
  Mod3dCameraPreset,
  Mod3dPickedMesh,
  Mod3dScenePayload,
} from '../engine/webGpuEngineTypes';
import { buildDefaultToggleVars, computeHiddenDrawIdsByCondition } from '../engine/conditionEval';
import { invalidateMod3dSceneCache } from '../engine/loadMod3dScene';
import { isExternalAssetRef } from '../engine/webGpuEngineHelpers';
import { useMod3dScene } from '../hooks/useMod3dScene';
import { SharedWebGpuViewport } from './SharedWebGpuViewport';

interface LiveMod3dViewportProps {
  gameId: string | null;
  folderPath: string;
  title: string;
  thumbnailPath: string | null;
  profileId: Mod3dShaderProfileId;
  config: Mod3dLightingConfig;
  qualityTier?: 'card' | 'studio';
  maxTextureDim?: number;
  payloadOverride?: Mod3dScenePayload;
  isLoadingOverride?: boolean;
  hiddenDrawIdsOverride?: ReadonlySet<string>;
  lightMapOverrides?: Record<string, string> | null;
  meshGeometryOverrides?: Record<string, MeshGeometryOverride> | null;
  overrideToggleVars?: Record<string, number> | null;
  showControls?: boolean;
  inspectMode?: boolean;
  onToggleInspectMode?: () => void;
  onPickMesh?: (hit: Mod3dPickedMesh) => void;
  compareOriginal?: boolean;
  onToggleCompareOriginal?: () => void;
  onLightingPresetChange?: (preset: LightingPresetId) => void;
  onDownloadFace?: () => void | boolean | Promise<void | boolean>;
  downloadingFace?: boolean;
  jiggleIntensity?: number;
  onViewportHandle?: (handle: WebGpuViewportHandle | null) => void;
  className?: string;
  onSnapshotResolved?: (folderPath: string, snapshotUrl: string) => void;
}

function resolveKeyedOverride<T>(
  relPath: string | null | undefined,
  overrides: Record<string, T>,
): T | null {
  if (!relPath) return null;
  const norm = relPath.replace(/\\/g, '/').replace(/^\.\//, '').toLowerCase();
  const entries = Object.entries(overrides).map(([key, val]) => ({
    keyNorm: key.replace(/\\/g, '/').replace(/^\.\//, '').toLowerCase(),
    val,
  }));
  // Pass 1: exact relative path match across all keys (critical for multi-variant mods
  // where subfolders share the same filename like `0Default/ChioriPosition.buf`).
  const exact = entries.find((e) => e.keyNorm === norm);
  if (exact) return exact.val;
  // Pass 2: basename fallback only when no exact path matched.
  const relBase = norm.split('/').pop();
  if (!relBase) return null;
  const byBase = entries.find((e) => e.keyNorm.split('/').pop() === relBase);
  return byBase ? byBase.val : null;
}

export function LiveMod3dViewport({
  gameId,
  folderPath,
  title,
  thumbnailPath,
  profileId,
  config,
  qualityTier = 'card',
  maxTextureDim,
  payloadOverride,
  isLoadingOverride = false,
  hiddenDrawIdsOverride,
  lightMapOverrides = null,
  meshGeometryOverrides = null,
  overrideToggleVars = null,
  showControls = false,
  inspectMode = false,
  onToggleInspectMode,
  onPickMesh,
  compareOriginal = false,
  onToggleCompareOriginal,
  onLightingPresetChange,
  onDownloadFace,
  downloadingFace = false,
  jiggleIntensity = 0,
  onViewportHandle,
  className = 'h-full w-full',
  onSnapshotResolved,
}: LiveMod3dViewportProps) {
  const { t } = useTranslation(['preview', 'common']);
  const useExternalPayload = payloadOverride !== undefined;
  const resolvedMaxTextureDim = maxTextureDim ?? (qualityTier === 'studio' ? 2048 : 512);
  const loadedScene = useMod3dScene({
    gameId,
    folderPath,
    title,
    thumbnailPath,
    profileId,
    presetId: config.preset,
    maxTextureDim: resolvedMaxTextureDim,
    enabled: !useExternalPayload && Boolean(gameId && folderPath),
  });
  const payload = payloadOverride ?? loadedScene.payload;
  const isLoading = useExternalPayload ? isLoadingOverride : loadedScene.isLoading;
  const { fingerprint, snapshotPath, snapshotUrl, saveSnapshot } = loadedScene;

  const effectivePayload = useMemo(() => {
    const hasTexOverrides = Boolean(
      !compareOriginal && lightMapOverrides && Object.keys(lightMapOverrides).length > 0,
    );
    const hasGeoOverrides = Boolean(
      !compareOriginal && meshGeometryOverrides && Object.keys(meshGeometryOverrides).length > 0,
    );
    if (!hasTexOverrides && !hasGeoOverrides) {
      return payload;
    }
    const autoFaceUrl = lightMapOverrides?.__emmm_auto_face__ ?? null;
    return {
      ...payload,
      meshes: payload.meshes.map((mesh) => {
        let nextMesh = mesh;
        if (hasGeoOverrides && meshGeometryOverrides) {
          const geoOverride = resolveKeyedOverride(mesh.vertexBufferRelPath, meshGeometryOverrides);
          if (geoOverride && geoOverride.positions.length === mesh.positions.length) {
            nextMesh = {
              ...nextMesh,
              positions: geoOverride.positions,
              ...(geoOverride.normals &&
              mesh.normals &&
              geoOverride.normals.length === mesh.normals.length
                ? { normals: geoOverride.normals }
                : {}),
            };
          }
        }
        if (!hasTexOverrides || !lightMapOverrides || !nextMesh.textures) return nextMesh;
        const lmOverride = resolveKeyedOverride(
          nextMesh.textures.lightMapRelPath,
          lightMapOverrides,
        );
        let diffOverride = resolveKeyedOverride(
          nextMesh.textures.diffuseRelPath,
          lightMapOverrides,
        );
        if (!diffOverride && autoFaceUrl) {
          const relLower = (nextMesh.textures.diffuseRelPath ?? '').toLowerCase();
          const isFallbackOrExternal =
            !nextMesh.textures.diffuseRelPath ||
            isExternalAssetRef(nextMesh.textures.diffuseRelPath);
          const meshIdLower = (nextMesh.id ?? '').toLowerCase();
          const isTemplateEyes =
            meshIdLower.startsWith('baseasset-efmi-template-') && meshIdLower.endsWith('-eyes');
          const looksLikeFace =
            !isTemplateEyes &&
            ((nextMesh.label ?? '').toLowerCase().includes('face') ||
              meshIdLower.includes('face') ||
              relLower.includes('face'));
          if (isFallbackOrExternal && looksLikeFace) {
            diffOverride = autoFaceUrl;
          }
        }
        const nmOverride = resolveKeyedOverride(
          nextMesh.textures.normalMapRelPath,
          lightMapOverrides,
        );
        if (!lmOverride && !diffOverride && !nmOverride) return nextMesh;
        return {
          ...nextMesh,
          textures: {
            ...nextMesh.textures,
            ...(lmOverride ? { lightMapUrl: lmOverride } : {}),
            ...(diffOverride ? { diffuseUrl: diffOverride } : {}),
            ...(nmOverride ? { normalMapUrl: nmOverride } : {}),
          },
        };
      }),
    };
  }, [compareOriginal, lightMapOverrides, meshGeometryOverrides, payload]);

  const [viewportHandle, setViewportHandle] = useState<WebGpuViewportHandle | null>(null);
  const [autoRotate, setAutoRotate] = useState(false);
  const [animationMode, setAnimationMode] = useState<Mod3dAnimationMode>('pose');
  const [lightingMenuOpen, setLightingMenuOpen] = useState(false);
  const [exportMenuOpen, setExportMenuOpen] = useState(false);
  const [exportBusy, setExportBusy] = useState(false);
  const [recordProgress, setRecordProgress] = useState<number | null>(null);
  const [localDownloadingFace, setLocalDownloadingFace] = useState(false);
  const lightingMenuRef = useRef<HTMLDivElement | null>(null);
  const exportMenuRef = useRef<HTMLDivElement | null>(null);
  const recordAbortRef = useRef<AbortController | null>(null);
  const closeLightingMenu = useCallback(() => setLightingMenuOpen(false), []);
  const closeExportMenu = useCallback(() => setExportMenuOpen(false), []);
  useDismissOnOutside(lightingMenuOpen, lightingMenuRef, closeLightingMenu);
  useDismissOnOutside(exportMenuOpen, exportMenuRef, closeExportMenu);
  const faceMatchRe = useMemo(
    () => (profileId === 'gimi_toon' ? /face/i : /face|head/i),
    [profileId],
  );
  const hasFaceMesh =
    !isLoading &&
    payload.meshes.length > 0 &&
    (payload.meshes.some((m) => faceMatchRe.test(m.label ?? m.id ?? '')) ||
      (profileId === 'wwmi_normal_data' && payload.meshes.length >= 2));
  const faceSource = useMemo<'none' | 'mod' | 'fbx' | 'base_asset'>(() => {
    if (!hasFaceMesh) return 'none';
    if (payload.faceSource && payload.faceSource !== 'none') return payload.faceSource;
    for (const m of payload.meshes) {
      if (!faceMatchRe.test(m.label ?? m.id ?? '')) continue;
      if (m.id?.startsWith('fbx-face-fill-')) return 'fbx';
      if (isExternalAssetRef(m.vertexBufferRelPath)) {
        return 'base_asset';
      }
    }
    return 'mod';
  }, [faceMatchRe, hasFaceMesh, payload.faceSource, payload.meshes]);
  const missingFaceMesh = !isLoading && payload.meshes.length > 0 && !hasFaceMesh;
  const faceWarnings = useMemo(
    () => loadedScene.warnings.filter((w) => /fbx|face|base asset|rate limit/i.test(w)),
    [loadedScene.warnings],
  );
  const showFaceStatusBadge = showControls && !isLoading && hasFaceMesh;
  const canDownloadFaceIn3d =
    showControls &&
    missingFaceMesh &&
    (Boolean(onDownloadFace) || (Boolean(gameId) && Boolean(folderPath)));
  const isFaceDownloading = downloadingFace || localDownloadingFace;

  const triggerDownloadFace = useCallback(async () => {
    if (onDownloadFace) {
      if (downloadingFace) return;
      const res = await onDownloadFace();
      if (!useExternalPayload && res !== false) {
        loadedScene.reload();
      }
      return;
    }
    if (!gameId || !folderPath || localDownloadingFace) return;
    setLocalDownloadingFace(true);
    try {
      const ok = await commands.downloadMod3dFaceAssetsCmd(gameId, folderPath);
      if (ok) {
        invalidateMod3dSceneCache(gameId, folderPath);
        loadedScene.reload();
        toast.success(t('preview:studio3d.download_face_success'));
      } else {
        toast.info(t('preview:studio3d.download_face_not_found'));
      }
    } catch (err) {
      toast.error(formatAppError(err));
    } finally {
      setLocalDownloadingFace(false);
    }
  }, [
    downloadingFace,
    folderPath,
    gameId,
    loadedScene,
    localDownloadingFace,
    onDownloadFace,
    t,
    useExternalPayload,
  ]);
  const capturedKeyRef = useRef<string | null>(null);
  const pointerDownRef = useRef<{ x: number; y: number } | null>(null);

  const computedHiddenDrawIds = useMemo(() => {
    const vars = {
      ...buildDefaultToggleVars(payload.toggles),
      ...(compareOriginal ? {} : (overrideToggleVars ?? {})),
    };
    return computeHiddenDrawIdsByCondition(payload.meshes, vars);
  }, [compareOriginal, overrideToggleVars, payload.meshes, payload.toggles]);

  const activeHiddenDrawIds = hiddenDrawIdsOverride ?? computedHiddenDrawIds;

  useEffect(() => {
    onViewportHandle?.(viewportHandle);
  }, [onViewportHandle, viewportHandle]);

  useEffect(() => {
    viewportHandle?.setAutoRotate(autoRotate);
  }, [autoRotate, viewportHandle]);

  useEffect(() => {
    viewportHandle?.setAnimationMode?.(animationMode);
  }, [animationMode, viewportHandle]);

  useEffect(() => {
    viewportHandle?.setJiggleIntensity?.(compareOriginal ? 0 : jiggleIntensity);
  }, [compareOriginal, jiggleIntensity, viewportHandle]);

  useEffect(() => {
    return () => {
      recordAbortRef.current?.abort();
      recordAbortRef.current = null;
    };
  }, []);

  const safeFileStem = useMemo(
    () =>
      (title || 'model')
        .replace(/[<>:"/\\|?*]/g, '_')
        .trim()
        .slice(0, 64) || 'model',
    [title],
  );

  const handleExportGlb = useCallback(async () => {
    if (!viewportHandle?.exportGlbBytes || exportBusy) return;
    setExportMenuOpen(false);
    setExportBusy(true);
    try {
      const destPath = await saveDialog({
        defaultPath: `${safeFileStem}.glb`,
        filters: [{ name: 'glTF Binary', extensions: ['glb'] }],
      });
      if (!destPath) return;
      const bytes = await viewportHandle.exportGlbBytes();
      if (!bytes || bytes.byteLength === 0) {
        throw new Error('GLB export returned empty bytes.');
      }
      await commands.saveStudioExportBytesCmd(destPath, Array.from(bytes));
      const file = destPath.split(/[\\/]/).pop() ?? `${safeFileStem}.glb`;
      toast.success(t('preview:studio3d.export_saved', { file }));
    } catch (err) {
      toast.error(t('preview:studio3d.export_failed', { error: formatAppError(err) }));
    } finally {
      setExportBusy(false);
    }
  }, [exportBusy, safeFileStem, t, viewportHandle]);

  const handleRecordWebm = useCallback(
    async (kind: 'turntable' | 'head_turn') => {
      if (!viewportHandle?.recordShowcaseWebm || exportBusy || recordProgress !== null) return;
      setExportMenuOpen(false);
      const destPath = await saveDialog({
        defaultPath: `${safeFileStem}-${kind}.webm`,
        filters: [{ name: 'WebM Video', extensions: ['webm'] }],
      });
      if (!destPath) return;
      const abort = new AbortController();
      recordAbortRef.current = abort;
      setRecordProgress(0);
      setExportBusy(true);
      try {
        const bytes = await viewportHandle.recordShowcaseWebm(kind, {
          signal: abort.signal,
          onProgress: (p) => setRecordProgress(Math.round(p * 100)),
        });
        await commands.saveStudioExportBytesCmd(destPath, Array.from(bytes));
        const file = destPath.split(/[\\/]/).pop() ?? `${safeFileStem}-${kind}.webm`;
        toast.success(t('preview:studio3d.export_saved', { file }));
      } catch (err) {
        if (!abort.signal.aborted) {
          toast.error(t('preview:studio3d.export_failed', { error: formatAppError(err) }));
        }
      } finally {
        recordAbortRef.current = null;
        setRecordProgress(null);
        setExportBusy(false);
      }
    },
    [exportBusy, recordProgress, safeFileStem, t, viewportHandle],
  );

  useEffect(() => {
    if (!useExternalPayload && snapshotUrl) {
      onSnapshotResolved?.(folderPath, snapshotUrl);
    }
  }, [folderPath, onSnapshotResolved, snapshotUrl, useExternalPayload]);

  useEffect(() => {
    if (
      useExternalPayload ||
      !viewportHandle ||
      isLoading ||
      snapshotPath ||
      !fingerprint ||
      payload.meshes.length === 0
    ) {
      return;
    }
    const captureKey = `${folderPath}::${fingerprint}::${config.preset}`;
    if (capturedKeyRef.current === captureKey) return;

    let cancelled = false;
    const rafId = requestAnimationFrame(() => {
      void (async () => {
        await viewportHandle.waitUntilReady();
        if (cancelled) return;
        const base64 = await viewportHandle.captureSnapshotBase64();
        if (cancelled || !base64) return;
        capturedKeyRef.current = captureKey;
        const savedPath = await saveSnapshot(base64);
        if (!cancelled && savedPath) {
          onSnapshotResolved?.(folderPath, getFileUrl(savedPath));
        }
      })();
    });

    return () => {
      cancelled = true;
      cancelAnimationFrame(rafId);
    };
  }, [
    config.preset,
    fingerprint,
    folderPath,
    isLoading,
    onSnapshotResolved,
    payload.meshes.length,
    saveSnapshot,
    snapshotPath,
    useExternalPayload,
    viewportHandle,
  ]);

  const viewport = (
    <SharedWebGpuViewport
      payload={effectivePayload}
      config={config}
      hiddenDrawIds={activeHiddenDrawIds}
      qualityTier={qualityTier}
      isLoading={isLoading}
      fallbackImageUrl={payload.previewTextureUrl}
      className={className}
      onReadyHandle={setViewportHandle}
    />
  );

  const canPick = Boolean(inspectMode && onPickMesh);
  if (!showControls && !canPick) {
    return viewport;
  }

  return (
    <div
      className={`relative ${className} ${canPick ? 'cursor-crosshair' : ''}`}
      onPointerDown={
        canPick
          ? (e) => {
              pointerDownRef.current = { x: e.clientX, y: e.clientY };
            }
          : undefined
      }
      onPointerUp={
        canPick
          ? (e) => {
              const down = pointerDownRef.current;
              pointerDownRef.current = null;
              if (!down || !viewportHandle?.pickMeshAtClientPoint || !onPickMesh) return;
              const dist = Math.hypot(e.clientX - down.x, e.clientY - down.y);
              if (dist > 6) return;
              const hit = viewportHandle.pickMeshAtClientPoint(e.clientX, e.clientY);
              if (hit) {
                onPickMesh(hit);
              }
            }
          : undefined
      }
    >
      {viewport}

      {showControls &&
        (onToggleInspectMode ||
          onLightingPresetChange ||
          canDownloadFaceIn3d ||
          showFaceStatusBadge ||
          faceWarnings.length > 0) && (
          <div className="pointer-events-none absolute top-3 left-3 right-3 flex flex-wrap items-center justify-between gap-2">
            {onToggleInspectMode ? (
              <button
                type="button"
                aria-pressed={inspectMode}
                title={t('common:glossy_skin.inspect_hint')}
                className={`pointer-events-auto btn btn-xs h-7 min-h-7 gap-1.5 shadow-sm backdrop-blur ${
                  inspectMode
                    ? 'btn-primary'
                    : 'border border-base-content/15 bg-base-100/80 hover:bg-base-100'
                }`}
                onClick={onToggleInspectMode}
              >
                <MousePointerClick size={13} aria-hidden="true" />
                {t('common:glossy_skin.inspect_mode')}
              </button>
            ) : (
              <span />
            )}

            {inspectMode && (
              <div className="rounded-full border border-primary/35 bg-base-100/90 px-3 py-1 text-[11px] font-medium text-primary shadow backdrop-blur">
                {t('common:glossy_skin.inspect_hint')}
              </div>
            )}

            <div className="pointer-events-auto flex items-center gap-1.5">
              {showFaceStatusBadge && (
                <span
                  className="inline-flex h-7 items-center gap-1.5 rounded-lg border border-success/35 bg-success/15 px-2.5 text-[11px] font-medium text-success shadow-sm backdrop-blur"
                  title={
                    faceSource === 'fbx'
                      ? t('preview:studio3d.face_active_fbx')
                      : faceSource === 'base_asset'
                        ? t('preview:studio3d.face_active_base')
                        : t('preview:studio3d.face_active_mod')
                  }
                >
                  <CheckCircle2 size={12} aria-hidden="true" />
                  <span>
                    {faceSource === 'fbx'
                      ? t('preview:studio3d.face_active_fbx')
                      : faceSource === 'base_asset'
                        ? t('preview:studio3d.face_active_base')
                        : t('preview:studio3d.face_active_mod')}
                  </span>
                </span>
              )}
              {faceWarnings.length > 0 && !hasFaceMesh && (
                <span
                  className="inline-flex h-7 items-center gap-1 rounded-lg border border-warning/40 bg-warning/15 px-2 text-[11px] font-medium text-warning shadow-sm backdrop-blur"
                  title={faceWarnings.join('\n')}
                >
                  <AlertTriangle size={12} aria-hidden="true" />
                  <span>{t('preview:studio3d.face_warning_hint')}</span>
                </span>
              )}
              {canDownloadFaceIn3d && (
                <button
                  type="button"
                  disabled={isFaceDownloading}
                  className="btn btn-accent btn-xs h-7 min-h-7 gap-1.5 shadow-sm backdrop-blur"
                  onClick={() => void triggerDownloadFace()}
                >
                  {isFaceDownloading ? (
                    <Loader2 size={12} className="animate-spin" aria-hidden="true" />
                  ) : (
                    <Download size={12} aria-hidden="true" />
                  )}
                  <span>
                    {isFaceDownloading
                      ? t('preview:studio3d.downloading_face')
                      : t('preview:studio3d.download_face')}
                  </span>
                </button>
              )}
              {onLightingPresetChange && (
                <div ref={lightingMenuRef} className="relative">
                  <button
                    type="button"
                    aria-expanded={lightingMenuOpen}
                    className="btn btn-xs h-7 min-h-7 gap-1.5 border border-base-content/15 bg-base-100/80 shadow-sm backdrop-blur hover:bg-base-100"
                    onClick={() => setLightingMenuOpen((prev) => !prev)}
                  >
                    <Sun size={12} className="opacity-75" aria-hidden="true" />
                    <span>{t(`preview:studio3d.preset_${config.preset}`)}</span>
                    <ChevronDown size={11} className="opacity-65" aria-hidden="true" />
                  </button>
                  {lightingMenuOpen && (
                    <div className="absolute right-0 z-20 mt-1 flex w-32 flex-col gap-0.5 rounded-xl border border-base-content/15 bg-base-100/95 p-1 shadow-lg backdrop-blur">
                      {LIGHTING_PRESET_IDS.map((presetId) => (
                        <button
                          key={presetId}
                          type="button"
                          aria-pressed={config.preset === presetId}
                          className={`btn btn-xs justify-start ${
                            config.preset === presetId ? 'btn-primary' : 'btn-ghost'
                          }`}
                          onClick={() => {
                            onLightingPresetChange(presetId);
                            setLightingMenuOpen(false);
                          }}
                        >
                          {t(`preview:studio3d.preset_${presetId}`)}
                        </button>
                      ))}
                    </div>
                  )}
                </div>
              )}
            </div>
          </div>
        )}

      {showControls && (
        <div className="pointer-events-none absolute right-3 bottom-3 left-3 flex flex-wrap items-center justify-between gap-2">
          {payload.hasFaceOrTextureOverrideOnly && !isLoading ? (
            <div className="rounded-md border border-base-content/10 bg-base-100/80 px-2 py-0.5 text-[11px] text-base-content/70 backdrop-blur">
              {t('preview:studio3d.texture_only_notice')}
            </div>
          ) : payload.meshes.length === 0 && !isLoading ? (
            <div className="rounded-md border border-base-content/10 bg-base-100/80 px-2 py-0.5 text-[11px] text-base-content/70 backdrop-blur">
              {t('preview:studio3d.no_geometry')}
            </div>
          ) : (
            <span
              className="pointer-events-auto inline-flex h-7 w-7 items-center justify-center rounded-full border border-base-content/15 bg-base-100/80 text-base-content/70 backdrop-blur"
              title={t('preview:studio3d.controls_hint')}
              aria-label={t('preview:studio3d.controls_help')}
            >
              <HelpCircle size={13} aria-hidden="true" />
            </span>
          )}

          <div className="pointer-events-auto inline-flex flex-wrap items-center gap-0.5 rounded-2xl border border-base-content/15 bg-base-100/85 p-1 shadow-md backdrop-blur">
            {onToggleCompareOriginal && (
              <>
                <div className="inline-flex items-center gap-0.5 rounded-xl bg-base-200/70 p-0.5">
                  <button
                    type="button"
                    aria-pressed={compareOriginal}
                    className={`btn btn-xs h-6 min-h-6 gap-1 px-2 ${
                      compareOriginal ? 'btn-warning shadow-sm' : 'btn-ghost'
                    }`}
                    onClick={() => {
                      if (!compareOriginal) onToggleCompareOriginal();
                    }}
                  >
                    <Eye size={11} aria-hidden="true" />
                    {t('common:glossy_skin.peek_original')}
                  </button>
                  <button
                    type="button"
                    aria-pressed={!compareOriginal}
                    className={`btn btn-xs h-6 min-h-6 px-2 ${
                      !compareOriginal ? 'btn-neutral shadow-sm' : 'btn-ghost'
                    }`}
                    onClick={() => {
                      if (compareOriginal) onToggleCompareOriginal();
                    }}
                  >
                    {t('common:glossy_skin.compare_edited')}
                  </button>
                </div>
                <span className="mx-1 h-4 w-px bg-base-content/15" aria-hidden="true" />
              </>
            )}
            {(['front', 'side', 'back', 'portrait'] as Mod3dCameraPreset[]).map((preset) => (
              <button
                key={preset}
                type="button"
                className="btn btn-ghost btn-xs h-6 min-h-6 px-2"
                onClick={() => viewportHandle?.setCameraPreset(preset)}
              >
                {t(`preview:studio3d.camera_${preset}`)}
              </button>
            ))}
            <span className="mx-1 h-4 w-px bg-base-content/15" aria-hidden="true" />
            <div className="inline-flex items-center gap-0.5 rounded-xl bg-base-200/70 p-0.5">
              {(['pose', 'idle'] as const).map((animId) => (
                <button
                  key={animId}
                  type="button"
                  aria-pressed={animationMode === animId}
                  className={`btn btn-xs h-6 min-h-6 px-2 ${
                    animationMode === animId ? 'btn-primary shadow-sm' : 'btn-ghost'
                  }`}
                  onClick={() => setAnimationMode(animId)}
                >
                  {t(`preview:studio3d.anim_${animId}`)}
                </button>
              ))}
            </div>
            {jiggleIntensity > 0 && !compareOriginal && (
              <button
                type="button"
                className="btn btn-ghost btn-xs h-6 min-h-6 gap-1 px-2 text-accent"
                title={t('preview:studio3d.jiggle_bounce')}
                onClick={() => viewportHandle?.triggerJiggleImpulse?.(1.0)}
              >
                <Waves size={11} aria-hidden="true" />
                <span>{t('preview:studio3d.jiggle_bounce')}</span>
              </button>
            )}
            <span className="mx-1 h-4 w-px bg-base-content/15" aria-hidden="true" />
            <button
              type="button"
              aria-pressed={autoRotate}
              className={`btn btn-xs h-6 min-h-6 gap-1 px-2 ${
                autoRotate ? 'btn-primary shadow-sm' : 'btn-ghost'
              }`}
              onClick={() => setAutoRotate((prev) => !prev)}
            >
              <RotateCw size={11} aria-hidden="true" />
              {t('preview:studio3d.turntable')}
            </button>
            {recordProgress !== null ? (
              <button
                type="button"
                className="btn btn-warning btn-xs h-6 min-h-6 gap-1 px-2"
                onClick={() => recordAbortRef.current?.abort()}
              >
                <Square size={10} aria-hidden="true" />
                <span>
                  {t('preview:studio3d.recording_stop')} {`(${recordProgress}%)`}
                </span>
              </button>
            ) : (
              <div ref={exportMenuRef} className="relative">
                <button
                  type="button"
                  disabled={exportBusy || payload.meshes.length === 0}
                  aria-expanded={exportMenuOpen}
                  className="btn btn-ghost btn-xs h-6 min-h-6 gap-1 px-2"
                  onClick={() => setExportMenuOpen((prev) => !prev)}
                >
                  {exportBusy ? (
                    <Loader2 size={11} className="animate-spin" aria-hidden="true" />
                  ) : (
                    <Download size={11} aria-hidden="true" />
                  )}
                  <span>{t('preview:studio3d.export_menu')}</span>
                </button>
                {exportMenuOpen && (
                  <div className="absolute right-0 bottom-8 z-20 flex w-48 flex-col gap-0.5 rounded-xl border border-base-content/15 bg-base-100/95 p-1 shadow-lg backdrop-blur">
                    <button
                      type="button"
                      className="btn btn-ghost btn-xs justify-start gap-1.5"
                      onClick={() => void handleExportGlb()}
                    >
                      <Download size={11} aria-hidden="true" />
                      {t('preview:studio3d.export_glb')}
                    </button>
                    <button
                      type="button"
                      className="btn btn-ghost btn-xs justify-start gap-1.5"
                      onClick={() => void handleRecordWebm('turntable')}
                    >
                      <Video size={11} aria-hidden="true" />
                      {t('preview:studio3d.record_turntable')}
                    </button>
                    <button
                      type="button"
                      className="btn btn-ghost btn-xs justify-start gap-1.5"
                      onClick={() => void handleRecordWebm('head_turn')}
                    >
                      <Video size={11} aria-hidden="true" />
                      {t('preview:studio3d.record_head_turn')}
                    </button>
                  </div>
                )}
              </div>
            )}
            <button
              type="button"
              className="btn btn-ghost btn-xs h-6 min-h-6 gap-1 px-2"
              title={t('preview:studio3d.reset_camera')}
              onClick={() => viewportHandle?.resetView()}
            >
              <RotateCcw size={11} aria-hidden="true" />
              <span className="sr-only">{t('preview:studio3d.reset_camera')}</span>
            </button>
          </div>
        </div>
      )}
    </div>
  );
}
