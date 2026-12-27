import { useCallback, useEffect, useState } from 'react';
import type { WorkspaceExplorerNode } from '@/entities/workspace';
import {
  disposePooledCardViewport,
  invalidateMod3dSceneCache,
  loadPersistedLightingConfig,
  preloadWebGpuEngine,
  resolveGameShaderProfileId,
  useMod3dScene,
  type Mod3dLightingConfig,
} from '@/features/mod-3d-viewer';

interface UseFolderGridStudioParams {
  activeGameId: string | null;
  gameType: number | null | undefined;
  viewMode: string;
  safeModeActive: boolean;
}

export function useFolderGridStudio({
  activeGameId,
  gameType,
  viewMode,
  safeModeActive,
}: UseFolderGridStudioParams) {
  const [studioFolder, setStudioFolder] = useState<WorkspaceExplorerNode | null>(null);
  const [snapshotUrls, setSnapshotUrls] = useState<Record<string, string>>({});
  const [lightingConfig, setLightingConfig] = useState<Mod3dLightingConfig>(() =>
    loadPersistedLightingConfig(activeGameId),
  );
  const [studioToggleVars, setStudioToggleVars] = useState<Record<string, number> | undefined>(
    undefined,
  );

  useEffect(() => {
    setLightingConfig(loadPersistedLightingConfig(activeGameId));
    setSnapshotUrls({});
  }, [activeGameId]);

  useEffect(() => {
    const handleModMutated = (event: Event) => {
      const detail = (event as CustomEvent<{ gameId?: string; folderPath?: string }>).detail;
      if (
        !detail?.folderPath ||
        (activeGameId && detail.gameId && detail.gameId !== activeGameId)
      ) {
        return;
      }
      invalidateMod3dSceneCache(detail.gameId ?? activeGameId ?? undefined, detail.folderPath);
      setSnapshotUrls((prev) => {
        if (!(detail.folderPath! in prev)) return prev;
        const next = { ...prev };
        delete next[detail.folderPath!];
        return next;
      });
    };
    window.addEventListener('emmm:glossy-skin-mutated', handleModMutated);
    return () => window.removeEventListener('emmm:glossy-skin-mutated', handleModMutated);
  }, [activeGameId]);

  useEffect(() => {
    if (viewMode === 'cards3d' && !safeModeActive) {
      preloadWebGpuEngine();
      return;
    }
    disposePooledCardViewport();
  }, [viewMode, safeModeActive]);

  useEffect(() => () => disposePooledCardViewport(), []);

  useEffect(() => {
    setStudioToggleVars(undefined);
  }, [studioFolder?.path]);

  const activeProfileId = resolveGameShaderProfileId(gameType);
  const studioScene = useMod3dScene({
    gameId: activeGameId,
    folderPath: studioFolder?.path ?? null,
    title: studioFolder?.display_name || studioFolder?.name || '',
    thumbnailPath: studioFolder?.thumbnail_path ?? null,
    profileId: activeProfileId,
    presetId: lightingConfig.preset,
    toggleVars: studioToggleVars,
    enabled: Boolean(studioFolder && activeGameId && !safeModeActive),
  });

  const handleSnapshotResolved = useCallback((folderPath: string, snapshotUrl: string) => {
    setSnapshotUrls((prev) =>
      prev[folderPath] === snapshotUrl ? prev : { ...prev, [folderPath]: snapshotUrl },
    );
  }, []);

  return {
    studioFolder,
    setStudioFolder,
    snapshotUrls,
    lightingConfig,
    setLightingConfig,
    setStudioToggleVars,
    activeProfileId,
    studioScene,
    handleSnapshotResolved,
  };
}
