import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useQueryClient } from '@tanstack/react-query';
import { normalizeSkinOptions } from '@/entities/game-object';
import { commands } from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { publishQueryScopes } from '@/shared/lib/queryRefresh';
import { toast } from '@/shared/ui/toast';

export interface TargetSkinState {
  skinOptions: string[];
  selectedSkin: string;
  isUpdatingSkin: boolean;
  onChange: (nextValue: string) => void;
}

/**
 * Fetches custom skin options once per owner object so toggling read/edit mode
 * does not re-fetch or wipe the selected skin state.
 */
export function useTargetSkinState(
  gameId: string | null,
  modId: string | null,
  ownerObjectId: string | null,
  targetSkin: string | null,
): TargetSkinState {
  const { t } = useTranslation(['preview']);
  const queryClient = useQueryClient();
  const [skinOptions, setSkinOptions] = useState<string[]>([]);
  const [selectedSkin, setSelectedSkin] = useState<string>(targetSkin ?? '');
  const [isUpdatingSkin, setIsUpdatingSkin] = useState(false);

  useEffect(() => {
    setSelectedSkin(targetSkin ?? '');
  }, [targetSkin, modId]);

  useEffect(() => {
    if (!ownerObjectId || typeof commands.getObject !== 'function') {
      setSkinOptions(normalizeSkinOptions(null, [targetSkin], Boolean(targetSkin)));
      return;
    }
    let active = true;
    void commands
      .getObject(ownerObjectId)
      .then((obj) => {
        if (!active || !obj) return;
        setSkinOptions(normalizeSkinOptions(obj.custom_skins, [targetSkin], true));
      })
      .catch(() => {
        if (active) setSkinOptions(normalizeSkinOptions(null, [targetSkin], true));
      });
    return () => {
      active = false;
    };
  }, [ownerObjectId, targetSkin]);

  const handleTargetSkinChange = async (nextValue: string) => {
    if (!gameId || !modId) return;
    setIsUpdatingSkin(true);
    try {
      const resolved = await commands.setModTargetSkin(gameId, modId, nextValue || null);
      setSelectedSkin(resolved ?? '');
      void publishQueryScopes(queryClient, ['workspaceViewModel']);
      toast.success(
        nextValue
          ? t('preview:metadata.target_skin_saved', 'Target skin updated')
          : t('preview:metadata.target_skin_reset', 'Target skin reset to auto'),
      );
    } catch (error) {
      toast.error(
        t('preview:metadata.target_skin_failed', {
          error: formatAppError(error),
          defaultValue: `Failed to update target skin: ${formatAppError(error)}`,
        }),
      );
    } finally {
      setIsUpdatingSkin(false);
    }
  };

  return {
    skinOptions,
    selectedSkin,
    isUpdatingSkin,
    onChange: (nextValue: string) => {
      void handleTargetSkinChange(nextValue);
    },
  };
}
