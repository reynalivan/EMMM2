import { useCallback, useEffect, useRef, useState } from 'react';
import { commands } from '@/shared/api/tauri/bindings';
import type {
  StudioVariantUpsertInput,
  StudioVariantsManifest,
} from '@/shared/api/tauri/bindings.gen';
import { formatAppError } from '@/shared/lib/appError';
import { toast } from '@/shared/ui/toast';

const EMPTY_MANIFEST: StudioVariantsManifest = {
  cycle_key: 'ctrl alt v',
  cycle_back: 'ctrl alt shift v',
  variants: [],
};

interface UseVariantsOptions {
  open: boolean;
  gameId: string;
  folderPath: string;
  onMutated?: () => void;
  t: (key: string, params?: Record<string, unknown>) => string;
}

export function useVariantsController({
  open,
  gameId,
  folderPath,
  onMutated,
  t,
}: UseVariantsOptions) {
  const [manifest, setManifest] = useState<StudioVariantsManifest>(EMPTY_MANIFEST);
  const [activeVariantId, setActiveVariantId] = useState<string | 'original' | null>(null);
  const [busy, setBusy] = useState(false);
  const reqIdRef = useRef(0);

  const reload = useCallback(async () => {
    if (typeof commands.studioVariantsList !== 'function') return;
    const reqId = ++reqIdRef.current;
    try {
      const next = await commands.studioVariantsList(gameId, folderPath);
      if (reqId !== reqIdRef.current) return;
      setManifest(next);
    } catch (err) {
      if (reqId === reqIdRef.current) {
        toast.error(formatAppError(err));
      }
    }
  }, [folderPath, gameId]);

  useEffect(() => {
    reqIdRef.current += 1;
    setManifest(EMPTY_MANIFEST);
    setActiveVariantId(null);
    if (!open) {
      return;
    }
    void reload();
    return () => {
      reqIdRef.current += 1;
    };
  }, [folderPath, gameId, open, reload]);

  const upsert = useCallback(
    async (input: StudioVariantUpsertInput) => {
      if (typeof commands.studioVariantUpsert !== 'function') return null;
      setBusy(true);
      try {
        const res = await commands.studioVariantUpsert(gameId, folderPath, input);
        setManifest(res.manifest);
        const savedList = res.manifest.variants ?? [];
        const saved =
          (input.id
            ? savedList.find((v) => v.id === input.id)
            : savedList.find((v) => v.name === input.name.trim())) ??
          savedList[savedList.length - 1];
        if (saved) setActiveVariantId(saved.id);
        toast.success(t('glossy_skin.variant_saved_toast', { name: input.name }));
        if (res.warning) toast.info(res.warning);
        onMutated?.();
        return saved ?? null;
      } catch (err) {
        toast.error(formatAppError(err));
        return null;
      } finally {
        setBusy(false);
      }
    },
    [folderPath, gameId, onMutated, t],
  );

  const remove = useCallback(
    async (variantId: string): Promise<StudioVariantsManifest | null> => {
      if (typeof commands.studioVariantDelete !== 'function') return null;
      setBusy(true);
      try {
        const res = await commands.studioVariantDelete(gameId, folderPath, variantId);
        setManifest(res.manifest);
        if (activeVariantId === variantId) {
          setActiveVariantId((res.manifest.variants ?? [])[0]?.id ?? 'original');
        }
        toast.success(t('glossy_skin.variant_deleted_toast'));
        onMutated?.();
        return res.manifest;
      } catch (err) {
        toast.error(formatAppError(err));
        return null;
      } finally {
        setBusy(false);
      }
    },
    [activeVariantId, folderPath, gameId, onMutated, t],
  );

  const saveHotkeys = useCallback(
    async (cycleKey: string, cycleBack: string) => {
      if (typeof commands.studioVariantSetHotkeys !== 'function') return;
      setBusy(true);
      try {
        const res = await commands.studioVariantSetHotkeys(gameId, folderPath, cycleKey, cycleBack);
        setManifest(res.manifest);
        toast.success(t('glossy_skin.variant_hotkey_saved_toast'));
        onMutated?.();
      } catch (err) {
        toast.error(formatAppError(err));
      } finally {
        setBusy(false);
      }
    },
    [folderPath, gameId, onMutated, t],
  );

  return {
    manifest,
    activeVariantId,
    setActiveVariantId,
    busy,
    reload,
    upsert,
    remove,
    saveHotkeys,
  };
}
