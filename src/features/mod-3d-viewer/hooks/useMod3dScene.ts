import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { commands } from '@/shared/api/tauri/bindings';
import { getFileUrl } from '@/shared/lib/utils';
import { invalidateMod3dSceneCache, loadMod3dScene } from '../engine/loadMod3dScene';
import type { Mod3dScenePayload } from '../engine/webGpuEngine';
import type { Mod3dShaderProfileId } from '../model/shaderProfiles';

export interface UseMod3dSceneParams {
  gameId: string | null | undefined;
  folderPath: string | null | undefined;
  title: string;
  thumbnailPath: string | null;
  profileId: Mod3dShaderProfileId;
  presetId: string;
  maxTextureDim?: number;
  toggleVars?: Readonly<Record<string, number>>;
  enabled: boolean;
}

export interface UseMod3dSceneResult {
  payload: Mod3dScenePayload;
  warnings: string[];
  fingerprint: string | null;
  snapshotPath: string | null;
  snapshotUrl: string | null;
  isLoading: boolean;
  saveSnapshot: (imageBase64: string) => Promise<string | null>;
  reload: () => void;
}

export function buildFallbackMod3dPayload(
  title: string,
  profileId: Mod3dShaderProfileId,
  thumbnailPath: string | null,
): Mod3dScenePayload {
  return {
    title,
    profileId,
    previewTextureUrl: thumbnailPath ? getFileUrl(thumbnailPath) : null,
    meshes: [],
    toggles: [],
    hasEmissionMap: false,
    hasFaceOrTextureOverrideOnly: false,
    lightMapUrl: null,
    normalMapUrl: null,
    emissionMapUrl: null,
  };
}

export function useMod3dScene({
  gameId,
  folderPath,
  title,
  thumbnailPath,
  profileId,
  presetId,
  maxTextureDim = 2048,
  toggleVars,
  enabled,
}: UseMod3dSceneParams): UseMod3dSceneResult {
  const fallbackPayload = useMemo(
    () => buildFallbackMod3dPayload(title, profileId, thumbnailPath),
    [title, profileId, thumbnailPath],
  );

  const [state, setState] = useState<{
    key: string | null;
    payload: Mod3dScenePayload | null;
    warnings: string[];
    fingerprint: string | null;
    isLoading: boolean;
  }>({
    key: null,
    payload: null,
    warnings: [],
    fingerprint: null,
    isLoading: false,
  });

  const [snapshotState, setSnapshotState] = useState<{
    key: string | null;
    path: string | null;
  }>({
    key: null,
    path: null,
  });

  const activeKey =
    enabled && gameId && folderPath ? `${gameId}::${folderPath}::${maxTextureDim}` : null;
  const [refreshNonce, setRefreshNonce] = useState(0);
  const lastLoadedActiveKeyRef = useRef<string | null>(null);
  const reload = useCallback(() => {
    lastLoadedActiveKeyRef.current = null;
    invalidateMod3dSceneCache(gameId ?? undefined, folderPath ?? undefined);
    setRefreshNonce((prev) => prev + 1);
  }, [folderPath, gameId]);

  useEffect(() => {
    if (!enabled || !gameId || !folderPath) return;
    const handleGlossyMutated = (event: Event) => {
      const detail = (event as CustomEvent<{ gameId?: string; folderPath?: string }>).detail;
      if (detail?.gameId === gameId && detail?.folderPath === folderPath) {
        reload();
      }
    };
    window.addEventListener('emmm:glossy-skin-mutated', handleGlossyMutated);
    return () => window.removeEventListener('emmm:glossy-skin-mutated', handleGlossyMutated);
  }, [enabled, folderPath, gameId, reload]);
  const toggleKey = useMemo(() => {
    if (!toggleVars) return '';
    return Object.entries(toggleVars)
      .sort(([a], [b]) => a.localeCompare(b))
      .map(([k, v]) => `${k}=${v}`)
      .join('&');
  }, [toggleVars]);

  // Effect 1: Load manifest, active toggle branch buffers, and cached DDS previews.
  useEffect(() => {
    if (!enabled || !gameId || !folderPath || !activeKey) {
      return;
    }

    const reuseCachedManifest = lastLoadedActiveKeyRef.current === activeKey;
    let cancelled = false;
    setState((prev) => ({
      key: activeKey,
      payload: prev.key === activeKey ? prev.payload : fallbackPayload,
      warnings: prev.key === activeKey ? prev.warnings : [],
      fingerprint: prev.key === activeKey ? prev.fingerprint : null,
      isLoading: true,
    }));

    loadMod3dScene(gameId, folderPath, title, thumbnailPath, profileId, maxTextureDim, toggleVars, {
      reuseCachedManifest,
    })
      .then((result) => {
        if (cancelled) return;
        lastLoadedActiveKeyRef.current = activeKey;
        setState({
          key: activeKey,
          payload: result.payload,
          warnings: result.warnings,
          fingerprint: result.fingerprint,
          isLoading: false,
        });
      })
      .catch((error) => {
        console.warn('Failed to load live 3D mod scene:', error);
        if (cancelled) return;
        setState({
          key: activeKey,
          payload: fallbackPayload,
          warnings: [],
          fingerprint: null,
          isLoading: false,
        });
      });

    return () => {
      cancelled = true;
    };
    // toggleKey serializes toggleVars stably without unnecessary reloads.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [
    activeKey,
    enabled,
    fallbackPayload,
    folderPath,
    gameId,
    maxTextureDim,
    profileId,
    refreshNonce,
    thumbnailPath,
    title,
    toggleKey,
  ]);

  const matched = activeKey !== null && state.key === activeKey;
  const fingerprint = matched ? state.fingerprint : null;
  const snapshotKey =
    enabled && gameId && folderPath && fingerprint
      ? `${gameId}::${folderPath}::${fingerprint}::${presetId}`
      : null;

  // Effect 2: Lightweight snapshot cache lookup keyed by fingerprint + preset (no buffer reload).
  useEffect(() => {
    if (!enabled || !gameId || !folderPath || !fingerprint || !snapshotKey) {
      return;
    }

    let cancelled = false;
    commands
      .getMod3dSnapshotPathCmd(gameId, folderPath, fingerprint, presetId)
      .then((hit) => {
        if (!cancelled) {
          setSnapshotState({ key: snapshotKey, path: hit });
        }
      })
      .catch(() => {
        if (!cancelled) {
          setSnapshotState({ key: snapshotKey, path: null });
        }
      });

    return () => {
      cancelled = true;
    };
  }, [enabled, fingerprint, folderPath, gameId, presetId, snapshotKey]);

  const snapshotPath =
    snapshotKey !== null && snapshotState.key === snapshotKey ? snapshotState.path : null;

  const saveSnapshot = useCallback(
    async (imageBase64: string): Promise<string | null> => {
      if (!gameId || !folderPath || !fingerprint || !snapshotKey || !imageBase64.trim()) {
        return null;
      }
      try {
        const savedPath = await commands.saveMod3dSnapshotCmd(
          gameId,
          folderPath,
          fingerprint,
          presetId,
          imageBase64,
        );
        setSnapshotState({ key: snapshotKey, path: savedPath });
        return savedPath;
      } catch {
        return null;
      }
    },
    [fingerprint, folderPath, gameId, presetId, snapshotKey],
  );

  return {
    payload: matched && state.payload ? state.payload : fallbackPayload,
    warnings: matched ? state.warnings : [],
    fingerprint,
    snapshotPath,
    snapshotUrl: snapshotPath ? getFileUrl(snapshotPath) : null,
    isLoading: matched ? state.isLoading : false,
    saveSnapshot,
    reload,
  };
}
