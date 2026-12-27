import { useCallback, useEffect, useRef } from 'react';
import { subscribeTauriEvent } from '@/shared/lib/hooks/useTauriEvent';
import { useTranslation } from 'react-i18next';
import { GAME_OPTIONS, GameType } from '@/entities/game';
import { useSettingsValue } from '@/entities/settings';
import { useAppStore } from '@/app/store';
import { commands, type DeepLinkIntentDto } from '@/shared/api/tauri/bindings';
import { isDemoMode } from '@/shared/lib/appMode';
import { toast } from '@/shared/ui/toast';

function findMatchingGameId(
  games: ReadonlyArray<{ id: string; name: string; game_type: number }>,
  hint: string,
): string | null {
  const needle = hint.trim().toLowerCase();
  if (!needle) return null;
  const byId = games.find((g) => g.id.toLowerCase() === needle);
  if (byId) return byId.id;
  const byType = games.find((g) => {
    const key = GAME_OPTIONS[g.game_type as GameType]?.value?.toLowerCase();
    return key === needle;
  });
  if (byType) return byType.id;
  const byName = games.find((g) => g.name.toLowerCase() === needle);
  return byName?.id ?? null;
}

export function useDeepLinkListener(): void {
  const { t } = useTranslation(['layout', 'discover']);
  const { settings, isLoading } = useSettingsValue();
  const activeGameId = useAppStore((state) => state.activeGameId);
  const gamesRef = useRef(settings?.games ?? []);
  const coldStartTakenRef = useRef(false);

  useEffect(() => {
    gamesRef.current = settings?.games ?? [];
  }, [settings?.games]);

  const handleIntent = useCallback(
    async (intent: DeepLinkIntentDto) => {
      const store = useAppStore.getState();
      if (intent.kind === 'open_game') {
        const matched = findMatchingGameId(gamesRef.current, intent.game_target);
        if (!matched) {
          toast.warning(
            t('layout:game_selector.game_not_found', {
              target: intent.game_target,
              defaultValue: `Game "${intent.game_target}" was not found in your library.`,
            }),
          );
          return;
        }
        if (store.activeGameId !== matched) {
          await store.setActiveGameId(matched, { deferWorkspacePrefetch: true });
        }
        store.setWorkspaceView('mods');
        return;
      }

      if (intent.kind === 'open_discover_mod') {
        if (intent.game_hint) {
          const hintedGameId = findMatchingGameId(gamesRef.current, intent.game_hint);
          if (!hintedGameId) {
            toast.warning(
              t('layout:game_selector.game_not_found', {
                target: intent.game_hint,
                defaultValue: `Game "${intent.game_hint}" was not found — using the active game instead.`,
              }),
            );
          } else if (store.activeGameId !== hintedGameId) {
            await store.setActiveGameId(hintedGameId, { deferWorkspacePrefetch: true });
          }
        }
        const activeGameId = useAppStore.getState().activeGameId;
        if (!activeGameId) {
          toast.warning(t('layout:game_selector.no_active_game'));
          return;
        }
        if (typeof commands.resolveOneClickLinkCmd === 'function') {
          try {
            const routing = await commands.resolveOneClickLinkCmd(
              activeGameId,
              intent.mod_id,
              intent.file_id,
            );
            if (routing.route === 'already_installed') {
              toast.info(
                t(
                  'discover:deep_link.already_installed',
                  'This exact GameBanana file is already installed.',
                ),
              );
            } else if (routing.route === 'update_existing') {
              toast.info(
                t(
                  'discover:deep_link.update_existing',
                  'Mod is already linked locally — opening update view.',
                ),
              );
            }
          } catch {
            // Best-effort route classification; fall through to Discover modal.
          }
        }
        store.openDiscoverModTarget(intent.mod_id, intent.file_id, intent.game_hint);
      }
    },
    [t],
  );

  useEffect(() => {
    if (isDemoMode || isLoading || !settings || coldStartTakenRef.current) return;
    if (settings.games.length === 0 || activeGameId === null) return;
    coldStartTakenRef.current = true;
    let disposed = false;

    void commands
      .takePendingDeepLink()
      .then((pending) => {
        if (!disposed && pending) {
          void handleIntent(pending);
        }
      })
      .catch(() => undefined);

    return () => {
      disposed = true;
    };
  }, [settings, isLoading, activeGameId, handleIntent]);

  useEffect(() => {
    if (isDemoMode) return;
    return subscribeTauriEvent<DeepLinkIntentDto>('emmm:deep-link', ({ payload }) => {
      if (payload) {
        void handleIntent(payload);
      }
    });
  }, [handleIntent]);
}
