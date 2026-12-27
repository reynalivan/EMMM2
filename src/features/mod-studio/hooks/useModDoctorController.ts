import { useCallback, useEffect, useRef, useState } from 'react';
import { commands } from '@/shared/api/tauri/bindings';
import type {
  ModProfile,
  TextureBackupSummary,
  TextureBatchPlan,
} from '@/shared/api/tauri/bindings.gen';
import { formatAppError } from '@/shared/lib/appError';
import { toast } from '@/shared/ui/toast';

const TARGET_MAX_DIM = 2048;

interface UseModDoctorOptions {
  open: boolean;
  active: boolean;
  gameId: string;
  folderPath: string;
  onMutated?: () => void;
  t: (key: string, params?: Record<string, unknown>) => string;
}

export function useModDoctorController({
  open,
  active,
  gameId,
  folderPath,
  onMutated,
  t,
}: UseModDoctorOptions) {
  const [texPlan, setTexPlan] = useState<TextureBatchPlan | null>(null);
  const [texBackup, setTexBackup] = useState<TextureBackupSummary | null>(null);
  const [modProfile, setModProfile] = useState<ModProfile | null>(null);
  const [loading, setLoading] = useState(false);
  const [busy, setBusy] = useState(false);
  const reqIdRef = useRef(0);
  const loadedOnceRef = useRef(false);

  const scan = useCallback(async () => {
    if (typeof commands.textureToolsPreviewBatch !== 'function') return;
    const reqId = ++reqIdRef.current;
    setLoading(true);
    try {
      const [nextPlan, nextBackup, nextProfile] = await Promise.all([
        commands.textureToolsPreviewBatch(gameId, folderPath, TARGET_MAX_DIM),
        typeof commands.textureToolsInspectBackups === 'function'
          ? commands.textureToolsInspectBackups(gameId, folderPath)
          : Promise.resolve({ file_count: 0, total_bytes: 0 }),
        typeof commands.inspectModProfileCmd === 'function'
          ? commands.inspectModProfileCmd(gameId, folderPath).catch(() => null)
          : Promise.resolve(null),
      ]);
      if (reqId !== reqIdRef.current) return;
      setTexPlan(nextPlan);
      setTexBackup(nextBackup);
      setModProfile(nextProfile);
    } catch (err) {
      if (reqId === reqIdRef.current) {
        toast.error(formatAppError(err));
      }
    } finally {
      if (reqId === reqIdRef.current) {
        setLoading(false);
      }
    }
  }, [folderPath, gameId]);

  useEffect(() => {
    if (!open) {
      loadedOnceRef.current = false;
      setTexPlan(null);
      setTexBackup(null);
      setModProfile(null);
      return;
    }
    if (!active || loadedOnceRef.current) return;
    loadedOnceRef.current = true;
    void scan();
  }, [active, open, scan]);

  const handleOptimize2k = async () => {
    if (!texPlan || texPlan.actionable_count === 0) return;
    setBusy(true);
    try {
      const jobId = `doctor-${Date.now()}`;
      const res = await commands.textureToolsExecuteBatch(
        gameId,
        jobId,
        folderPath,
        texPlan.entries,
        {
          create_backup: true,
          allow_larger_output: false,
          generate_mipmaps: true,
          skip_linear_maps: true,
          encode_bc7_diffuse: false,
        },
      );
      toast.success(
        t('glossy_skin.doctor_optimize_done', {
          completed: res.completed,
          failed: res.failed,
        }),
      );
      onMutated?.();
      await scan();
    } catch (err) {
      toast.error(formatAppError(err));
    } finally {
      setBusy(false);
    }
  };

  const handleRestoreTextures = async () => {
    if (typeof commands.textureToolsRestoreBackups !== 'function') return;
    setBusy(true);
    try {
      const count = await commands.textureToolsRestoreBackups(gameId, folderPath);
      toast.success(t('glossy_skin.doctor_restore_tex_done', { count }));
      onMutated?.();
      await scan();
    } catch (err) {
      toast.error(formatAppError(err));
    } finally {
      setBusy(false);
    }
  };

  return {
    texPlan,
    texBackup,
    modProfile,
    loading,
    busy,
    scan,
    handleOptimize2k,
    handleRestoreTextures,
  };
}
