import { useCallback, useEffect, useRef, useState } from 'react';
import {
  invalidateMod3dSceneCache,
  type MeshGeometryOverride,
} from '@/features/mod-3d-viewer/@x/mod-studio';
import { commands } from '@/shared/api/tauri/bindings';
import type { BodyShapeParams, BodyShapePreviewPlan } from '@/shared/api/tauri/bindings.gen';
import { formatAppError } from '@/shared/lib/appError';
import { toast } from '@/shared/ui/toast';

export const DEFAULT_BODY_SHAPE_HOTKEY = 'ctrl alt b';

export const DEFAULT_BODY_SHAPE_PARAMS: BodyShapeParams = {
  chest: 0,
  waist_belly: 0,
  hips: 0,
  thighs: 0,
  anti_clip_conform: true,
  recompute_normals: true,
  variant_mode: false,
  variant_hotkey: DEFAULT_BODY_SHAPE_HOTKEY,
  extreme_mode: false,
  chest_multiplier: 1,
  chest_jiggle: 0,
};

export interface BodyShapePresetDef {
  id: string;
  chest: number;
  waist_belly: number;
  hips: number;
  thighs: number;
}

export const BODY_SHAPE_PRESETS: BodyShapePresetDef[] = [
  { id: 'original', chest: 0, waist_belly: 0, hips: 0, thighs: 0 },
  { id: 'slim_waist', chest: 10, waist_belly: -20, hips: 10, thighs: 5 },
  { id: 'hourglass', chest: 25, waist_belly: -22, hips: 28, thighs: 22 },
  { id: 'curvy', chest: 35, waist_belly: -10, hips: 38, thighs: 35 },
  { id: 'voluptuous', chest: 50, waist_belly: -5, hips: 48, thighs: 45 },
];

function decodeBase64ToFloat32(b64: string): Float32Array {
  const binary = window.atob(b64);
  const len = binary.length;
  const bytes = new Uint8Array(len);
  for (let i = 0; i < len; i += 1) {
    bytes[i] = binary.charCodeAt(i);
  }
  return new Float32Array(bytes.buffer, bytes.byteOffset, Math.floor(bytes.byteLength / 4));
}

interface UseBodyShapeOptions {
  open: boolean;
  active: boolean;
  show3dPreview: boolean;
  gameId: string;
  folderPath: string;
  onMutated?: () => void;
  t: (key: string, params?: Record<string, unknown>) => string;
}

export function useBodyShapeController({
  open,
  active,
  show3dPreview,
  gameId,
  folderPath,
  onMutated,
  t,
}: UseBodyShapeOptions) {
  const [plan, setPlan] = useState<BodyShapePreviewPlan | null>(null);
  const [loading, setLoading] = useState(false);
  const [busy, setBusy] = useState(false);
  const [previewLoading, setPreviewLoading] = useState(false);
  const [params, setParams] = useState<BodyShapeParams>(DEFAULT_BODY_SHAPE_PARAMS);
  const [selectedPaths, setSelectedPaths] = useState<Set<string>>(() => new Set());
  const [hasActiveShapeStatus, setHasActiveShapeStatus] = useState(false);
  const [meshOverrides, setMeshOverrides] = useState<Record<string, MeshGeometryOverride> | null>(
    null,
  );
  const reqIdRef = useRef(0);
  const previewReqIdRef = useRef(0);
  const loadedOnceRef = useRef(false);

  const isNeutral =
    params.chest === 0 &&
    params.waist_belly === 0 &&
    params.hips === 0 &&
    params.thighs === 0 &&
    (params.chest_jiggle ?? 0) === 0;

  // Lightweight eager status check on modal open so header badge reflects Body Shape immediately.
  useEffect(() => {
    if (!open || typeof commands.bodyShapeStatus !== 'function') {
      setHasActiveShapeStatus(false);
      return;
    }
    let cancelled = false;
    void commands
      .bodyShapeStatus(gameId, folderPath)
      .then((state) => {
        if (!cancelled) {
          setHasActiveShapeStatus(
            Boolean(
              state &&
              (state.chest !== 0 ||
                state.waist_belly !== 0 ||
                state.hips !== 0 ||
                state.thighs !== 0 ||
                (state.chest_jiggle ?? 0) > 0),
            ),
          );
        }
      })
      .catch(() => {
        if (!cancelled) setHasActiveShapeStatus(false);
      });
    return () => {
      cancelled = true;
    };
  }, [folderPath, gameId, open]);

  const loadPlan = useCallback(
    async (syncState = false): Promise<BodyShapePreviewPlan | null> => {
      const reqId = ++reqIdRef.current;
      setLoading(true);
      try {
        const next = await commands.bodyShapePreview(gameId, folderPath);
        if (reqId !== reqIdRef.current) return null;
        setPlan(next);
        setSelectedPaths(new Set(next.entries.filter((e) => e.recommended).map((e) => e.rel_path)));
        if (syncState) {
          if (next.active_state) {
            setParams({
              chest: next.active_state.chest,
              waist_belly: next.active_state.waist_belly,
              hips: next.active_state.hips,
              thighs: next.active_state.thighs,
              anti_clip_conform: next.active_state.anti_clip_conform ?? true,
              recompute_normals: next.active_state.recompute_normals ?? true,
              variant_mode: Boolean(next.active_state.variant_mode),
              variant_hotkey: next.active_state.variant_hotkey ?? DEFAULT_BODY_SHAPE_HOTKEY,
              extreme_mode: Boolean(next.active_state.extreme_mode),
              chest_multiplier:
                next.active_state.chest_multiplier === 4
                  ? 4
                  : next.active_state.chest_multiplier === 2 || next.active_state.extreme_mode
                    ? 2
                    : 1,
              chest_jiggle: next.active_state.chest_jiggle ?? 0,
            });
          } else {
            setParams(DEFAULT_BODY_SHAPE_PARAMS);
          }
        }
        return next;
      } catch (err) {
        if (reqId === reqIdRef.current) {
          toast.error(formatAppError(err));
        }
        return null;
      } finally {
        if (reqId === reqIdRef.current) {
          setLoading(false);
        }
      }
    },
    [folderPath, gameId],
  );

  useEffect(() => {
    if (!open) {
      loadedOnceRef.current = false;
      setMeshOverrides(null);
      return;
    }
    if (!active || loadedOnceRef.current) return;
    loadedOnceRef.current = true;
    void loadPlan(true);
  }, [active, loadPlan, open]);

  const ensureLoaded = useCallback(async (): Promise<BodyShapePreviewPlan | null> => {
    if (!open) return null;
    if (plan) return plan;
    loadedOnceRef.current = true;
    return loadPlan(false);
  }, [loadPlan, open, plan]);

  // Live 3D mesh geometry deformation preview (debounced 120ms).
  useEffect(() => {
    const reqId = ++previewReqIdRef.current;
    const shouldPreview = active || !isNeutral;
    if (!open || !shouldPreview || !show3dPreview || !plan?.supported || selectedPaths.size === 0) {
      setMeshOverrides(null);
      setPreviewLoading(false);
      return;
    }
    if (isNeutral && !plan.has_any_backup) {
      setMeshOverrides(null);
      setPreviewLoading(false);
      return;
    }
    const targets = Array.from(selectedPaths);
    const timer = window.setTimeout(() => {
      if (reqId !== previewReqIdRef.current) return;
      setPreviewLoading(true);
      void commands
        .bodyShapePreviewMeshes(gameId, folderPath, targets, params)
        .then((meshes) => {
          if (reqId !== previewReqIdRef.current) return;
          const nextMap: Record<string, MeshGeometryOverride> = {};
          for (const m of meshes) {
            nextMap[m.rel_path] = {
              positions: decodeBase64ToFloat32(m.positions_b64),
              normals: decodeBase64ToFloat32(m.normals_b64),
            };
          }
          setMeshOverrides(Object.keys(nextMap).length > 0 ? nextMap : null);
        })
        .catch((err) => {
          console.warn('bodyShapePreviewMeshes failed:', err);
          if (reqId === previewReqIdRef.current) setMeshOverrides(null);
        })
        .finally(() => {
          if (reqId === previewReqIdRef.current) setPreviewLoading(false);
        });
    }, 120);

    return () => {
      previewReqIdRef.current += 1;
      window.clearTimeout(timer);
    };
  }, [active, folderPath, gameId, isNeutral, open, params, plan, selectedPaths, show3dPreview]);

  const togglePath = (relPath: string) => {
    setSelectedPaths((prev) => {
      const next = new Set(prev);
      if (next.has(relPath)) next.delete(relPath);
      else next.add(relPath);
      return next;
    });
  };

  const applyPreset = (preset: BodyShapePresetDef) => {
    setParams((prev) => ({
      ...prev,
      chest: preset.chest,
      waist_belly: preset.waist_belly,
      hips: preset.hips,
      thighs: preset.thighs,
    }));
  };

  const resetSliders = () => {
    setParams((prev) => ({
      ...prev,
      chest: 0,
      waist_belly: 0,
      hips: 0,
      thighs: 0,
      extreme_mode: false,
      chest_multiplier: 1,
      chest_jiggle: 0,
    }));
  };

  const handleRevert = async () => {
    setBusy(true);
    try {
      const res = await commands.bodyShapeRevert(gameId, folderPath);
      if (res.failed > 0 && res.restored === 0) {
        toast.error(res.errors[0] ?? t('glossy_skin.body_revert_failed'));
      } else {
        toast.success(t('glossy_skin.body_revert_summary', { restored: res.restored }));
      }
      setMeshOverrides(null);
      setHasActiveShapeStatus(false);
      invalidateMod3dSceneCache(gameId, folderPath);
      window.dispatchEvent(
        new CustomEvent('emmm:glossy-skin-mutated', { detail: { gameId, folderPath } }),
      );
      onMutated?.();
      await loadPlan(true);
    } catch (err) {
      toast.error(formatAppError(err));
    } finally {
      setBusy(false);
    }
  };

  const handleApply = async (options?: { silent?: boolean }) => {
    if (isNeutral) {
      await handleRevert();
      return;
    }
    let targets = Array.from(selectedPaths);
    if (targets.length === 0) {
      const loaded = await ensureLoaded();
      targets = loaded ? loaded.entries.filter((e) => e.recommended).map((e) => e.rel_path) : [];
    }
    if (targets.length === 0) return;
    setBusy(true);
    try {
      const res = await commands.bodyShapeApply(gameId, folderPath, targets, params);
      if (res.failed > 0 && res.applied === 0) {
        toast.error(res.errors[0] ?? t('glossy_skin.body_apply_failed'));
      } else if (!options?.silent) {
        toast.success(
          t('glossy_skin.body_apply_summary', {
            applied: res.applied,
            skipped: res.skipped,
            failed: res.failed,
          }),
        );
      }
      setMeshOverrides(null);
      setHasActiveShapeStatus(!isNeutral && res.applied > 0);
      invalidateMod3dSceneCache(gameId, folderPath);
      window.dispatchEvent(
        new CustomEvent('emmm:glossy-skin-mutated', { detail: { gameId, folderPath } }),
      );
      onMutated?.();
      await loadPlan(false);
    } catch (err) {
      toast.error(formatAppError(err));
    } finally {
      setBusy(false);
    }
  };

  return {
    plan,
    loading,
    busy,
    previewLoading,
    params,
    setParams,
    selectedPaths,
    meshOverrides,
    hasActiveShapeStatus:
      hasActiveShapeStatus || Boolean(plan?.has_any_backup || plan?.active_state),
    isNeutral,
    togglePath,
    applyPreset,
    resetSliders,
    ensureLoaded,
    handleApply,
    handleRevert,
  };
}
