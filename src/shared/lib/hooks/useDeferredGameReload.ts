import { useCallback, useEffect, useRef, useState } from 'react';
import { subscribeTauriEvent } from '@/shared/lib/hooks/useTauriEvent';
import { useTranslation } from 'react-i18next';
import { commands } from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { isDemoMode } from '@/shared/lib/appMode';
import { toast } from '@/shared/ui/toast';

interface DeferredReloadEventPayload {
  gameId: string;
  pending: boolean;
  outcome: 'queued' | 'triggered' | 'cleared' | 'elevation_blocked_manual_required' | 'failed';
  message?: string | null;
}

export function useDeferredGameReload(gameId: string | null) {
  const { t } = useTranslation('layout');
  const [isPendingReload, setIsPendingReload] = useState(false);
  const [isReloading, setIsReloading] = useState(false);
  const [reloadBinding, setReloadBinding] = useState<string>('F10');
  const reloadBindingRef = useRef<string>('F10');
  const tRef = useRef(t);

  useEffect(() => {
    tRef.current = t;
  }, [t]);

  useEffect(() => {
    reloadBindingRef.current = reloadBinding;
  }, [reloadBinding]);

  useEffect(() => {
    setReloadBinding('F10');
    reloadBindingRef.current = 'F10';
    if (!gameId || isDemoMode) {
      setIsPendingReload(false);
      return;
    }
    let active = true;

    void commands
      .getPendingGameReload(gameId)
      .then((pending) => {
        if (active) setIsPendingReload(Boolean(pending));
      })
      .catch(() => {
        if (active) setIsPendingReload(false);
      });

    void commands
      .getReloadKey()
      .then((binding) => {
        if (active && binding) setReloadBinding(binding);
      })
      .catch(() => undefined);

    const unlisten = subscribeTauriEvent<DeferredReloadEventPayload>(
      'hotkeys:pending-reload-changed',
      ({ payload }) => {
        if (!active || !payload || payload.gameId !== gameId) return;
        setIsPendingReload(Boolean(payload.pending));
        const key = reloadBindingRef.current;
        if (payload.outcome === 'triggered') {
          toast.success(tRef.current('launch_bar.auto_reload_triggered', { key }));
        } else if (payload.outcome === 'elevation_blocked_manual_required') {
          toast.warning(
            payload.message || tRef.current('launch_bar.auto_reload_elevation_blocked', { key }),
          );
        }
      },
    );

    return () => {
      active = false;
      unlisten();
    };
  }, [gameId]);

  const dismissPendingReload = useCallback(async () => {
    if (!gameId) return;
    setIsPendingReload(false);
    if (!isDemoMode) {
      try {
        await commands.dismissPendingGameReload(gameId);
      } catch (error) {
        setIsPendingReload(true);
        toast.error(formatAppError(error));
      }
    }
  }, [gameId]);

  const reloadGameNow = useCallback(async () => {
    if (!gameId || isReloading) return;
    setIsReloading(true);
    try {
      const outcome = await commands.reloadGameConfigConfirmed();
      if (outcome.status === 'confirmed_by_user_ini') {
        setIsPendingReload(false);
        toast.success(
          t('launch_bar.reload_confirmed', {
            key: outcome.binding,
            defaultValue: `Reload confirmed via d3dx_user.ini (${outcome.binding})`,
          }),
        );
      } else if (outcome.status === 'sent_unconfirmed') {
        setIsPendingReload(false);
        toast.info(
          t('launch_bar.reload_sent_unconfirmed', {
            key: outcome.binding,
            defaultValue: `Sent ${outcome.binding} — reload not confirmed by d3dx_user.ini`,
          }),
        );
      } else if (outcome.status === 'game_not_running') {
        toast.warning(t('launch_bar.reload_game_not_running', 'Game is not running'));
      } else {
        toast.warning(
          outcome.message ||
            t('launch_bar.reload_manual_required', {
              key: outcome.binding ?? reloadBinding,
              defaultValue: `Manual reload required (${outcome.binding ?? reloadBinding})`,
            }),
        );
      }
    } catch (error) {
      toast.error(formatAppError(error));
    } finally {
      setIsReloading(false);
    }
  }, [gameId, isReloading, reloadBinding, t]);

  return {
    isPendingReload,
    isReloading,
    reloadBinding,
    dismissPendingReload,
    reloadGameNow,
  };
}
