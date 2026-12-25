import { useEffect, useRef } from 'react';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { useQueryClient } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import { X } from 'lucide-react';
import { useSettings } from '@/entities/settings';
import { useAppStore } from '@/app/store';
import { commands } from '@/shared/api/tauri/bindings';
import type { HotkeyNotice } from '@/shared/api/tauri/bindings.gen';
import { buildHotkeyNoticeView, HOTKEY_NOTICE_EVENT } from '@/shared/lib/hotkeyNotice';
import { publishRuntimeEvents } from '@/shared/lib/queryRefresh';
import type { RuntimeRefreshEvent } from '@/shared/lib/runtimeEffects';
import { useHotkeyNoticeStore } from './store';

export function HotkeyNoticeHost() {
  const { t } = useTranslation('settings');
  const queryClient = useQueryClient();
  const lastRefreshedSeqRef = useRef<number | null>(null);
  const { settings } = useSettings();
  const requestedGameId = useAppStore((state) => state.requestedGameId);
  const gameId = requestedGameId ? null : (settings?.active_game_id ?? null);
  const modsPath = settings?.games.find((game) => game.id === gameId)?.mod_path ?? null;
  const notice = useHotkeyNoticeStore((state) => state.notice);
  const runtime = useAppStore((state) => (gameId ? state.runtimeSyncByGame[gameId] : undefined));

  useEffect(() => {
    useHotkeyNoticeStore.getState().dismiss();
    if (!gameId || !modsPath) return;
    let disposed = false;
    let unlisten: UnlistenFn | undefined;
    const receive = (candidate: HotkeyNotice, refreshWorkspace: boolean) => {
      if (disposed) return;
      useHotkeyNoticeStore.getState().receive(candidate, gameId, modsPath);
      if (
        refreshWorkspace &&
        (candidate.kind === 'safe_mode_changed' || candidate.kind === 'collection_applied') &&
        lastRefreshedSeqRef.current !== candidate.sequence
      ) {
        lastRefreshedSeqRef.current = candidate.sequence;
        const events: RuntimeRefreshEvent[] = [
          'runtimeStateChanged',
          'collectionsChanged',
          'folderStructureChanged',
          'conflictsChanged',
          'previewChanged',
          'dashboardChanged',
          'activeKeybindingsChanged',
          ...(candidate.kind === 'safe_mode_changed' ? (['settingsChanged'] as const) : []),
        ];
        void publishRuntimeEvents(queryClient, { events, refetchType: 'active' });
      }
    };
    void listen<HotkeyNotice>(HOTKEY_NOTICE_EVENT, (event) => receive(event.payload, true))
      .then(async (stop) => {
        if (disposed) {
          stop();
          return;
        }
        unlisten = stop;
        try {
          const snapshot = await commands.getHotkeyNotice();
          if (snapshot) receive(snapshot, false);
        } catch (error: unknown) {
          if (!disposed)
            console.warn(
              'Hotkey feedback snapshot unavailable; live notifications remain subscribed.',
              error,
            );
        }
      })
      .catch((error: unknown) => {
        if (!disposed)
          console.error(
            'Hotkey feedback unavailable; restart EMMM to retry the notification listener.',
            error,
          );
      });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [gameId, modsPath, queryClient]);

  useEffect(() => {
    if (!notice) return;
    const timer = window.setTimeout(
      () => useHotkeyNoticeStore.getState().dismiss(notice.id),
      Math.max(0, notice.expires_at_ms - Date.now()),
    );
    const dismissOnEscape = (event: KeyboardEvent) => {
      if (
        event.key !== 'Escape' ||
        event.defaultPrevented ||
        document.querySelector('dialog[open], [aria-modal="true"]')
      )
        return;
      useHotkeyNoticeStore.getState().dismiss(notice.id);
    };
    document.addEventListener('keydown', dismissOnEscape);
    return () => {
      window.clearTimeout(timer);
      document.removeEventListener('keydown', dismissOnEscape);
    };
  }, [notice]);

  if (!notice || notice.game_id !== gameId || notice.mods_path !== modsPath) return null;
  const view = buildHotkeyNoticeView(
    notice,
    t,
    {
      hotkeys:
        (settings?.revision ?? 0) >= notice.settings_revision
          ? (settings?.hotkeys ?? notice.hotkeys)
          : notice.hotkeys,
      keyviewerEnabled:
        (settings?.revision ?? 0) >= notice.settings_revision
          ? (settings?.keyviewer?.enabled ?? notice.keyviewer_enabled)
          : notice.keyviewer_enabled,
    },
    runtime?.generation === notice.runtime_generation ? runtime : undefined,
  );

  return (
    <div
      className="pointer-events-none fixed inset-x-4 top-20 z-[var(--workspace-layer-overlay)] flex justify-center"
      data-testid="hotkey-notice-host"
      data-browser-overlay="true"
    >
      <section
        className="pointer-events-auto relative w-full max-w-2xl max-h-[calc(100dvh-6rem)] overflow-y-auto rounded-box border border-base-content/20 bg-base-200 p-6 text-base-content shadow-xl"
        role={notice.kind === 'failed' ? 'alert' : 'status'}
        aria-live={notice.kind === 'failed' ? 'assertive' : 'polite'}
        aria-atomic="true"
      >
        <button
          type="button"
          aria-label={t('hotkeys.feedback.dismiss')}
          className="btn btn-ghost absolute right-2 top-2 size-11 p-0"
          onClick={() => useHotkeyNoticeStore.getState().dismiss(notice.id)}
        >
          <X className="size-5" aria-hidden="true" />
        </button>
        <div className="flex flex-wrap items-center gap-2 pr-10">
          <p className="text-sm font-medium">
            {notice.game_name} · {view.title}
          </p>
          <span
            className={`badge badge-xs font-semibold ${
              notice.kind === 'failed'
                ? 'badge-error'
                : notice.safe_mode
                  ? 'badge-warning'
                  : 'badge-primary badge-outline'
            }`}
          >
            {notice.safe_mode
              ? t('hotkeys.feedback.badge_safe_mode', { defaultValue: 'SAFE MODE' })
              : notice.kind === 'failed'
                ? t('hotkeys.feedback.badge_error', { defaultValue: 'ERROR' })
                : t('hotkeys.feedback.badge_live', { defaultValue: 'LIVE' })}
          </span>
        </div>
        <p className="mt-2 break-words text-3xl font-semibold text-primary">{view.primary}</p>
        {view.origin && <p className="mt-1 break-words text-sm">{view.origin}</p>}
        <p className="mt-3 break-words text-sm">{view.detail}</p>
        <p className="mt-1 text-sm font-medium">{view.reload}</p>
        <h3 className="mt-5 border-t border-base-content/20 pt-3 text-xs font-semibold">
          {t('hotkeys.feedback.controls_heading')}
        </h3>
        <dl className="mt-2 grid grid-cols-1 gap-x-6 gap-y-2 sm:grid-cols-2">
          {view.hints.map((hint) => (
            <div
              key={hint.id}
              className="flex min-w-0 flex-wrap items-center justify-between gap-2 text-xs"
            >
              <dt className="text-base-content/80">{hint.label}</dt>
              <dd className="flex items-center gap-1.5 break-words font-mono">
                <kbd className="kbd kbd-xs font-mono">{hint.binding}</kbd>
                {!hint.enabled && (
                  <span className="font-sans text-base-content/55">
                    {t('hotkeys.feedback.inactive')}
                  </span>
                )}
              </dd>
            </div>
          ))}
        </dl>
      </section>
    </div>
  );
}
