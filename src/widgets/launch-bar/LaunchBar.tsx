import {
  AlertTriangle,
  ChevronDown,
  Play,
  RefreshCw,
  RotateCcw,
  ShieldOff,
  Shuffle,
  Terminal,
  X,
} from 'lucide-react';
import { useContext, useMemo, useState } from 'react';
import { createPortal } from 'react-dom';
import {
  isLaunchModeConfigured,
  launchConfiguredGame,
  requiresGameExecutable,
  shouldSkipAutoCloseAfterLaunch,
  useActiveGame,
  useRunningGameIds,
  useVanillaLaunchState,
  type LaunchMode,
} from '@/entities/game';
import { useSettingsValue } from '@/entities/settings';
import { commands } from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { toast } from '@/shared/ui/toast';
import { useActiveConflicts, useIgnoredActiveModConflictGroupKeys } from '@/features/mod-runtime';
import { useAppStore } from '@/app/store';
import { RandomizerModal } from '@/features/randomizer';
import { buildConflictModSetKey, openConflictModal } from '@/features/conflict-report';
import { useTranslation } from 'react-i18next';
import { LaunchMenuTargetContext } from '@/shared/ui/components/layout/LaunchMenuTargetContext';
import { useGuardedLaunch, type LaunchPhase } from '@/shared/lib/hooks/useGuardedLaunch';
import { useIdleReady } from '@/shared/lib/hooks/useIdleReady';
import { useDeferredGameReload } from '@/shared/lib/hooks/useDeferredGameReload';

const LAUNCH_PHASE_LABELS: Partial<Record<LaunchPhase, string>> = {
  starting: 'Starting…',
  pre_launch_hook: 'Running pre-launch hook…',
  launching_game: 'Launching game…',
  failed: 'Launch failed',
};

export default function LaunchBar() {
  const { t } = useTranslation(['layout']);
  const { activeGame } = useActiveGame();
  const { isGameRunning } = useRunningGameIds(Boolean(activeGame?.id));
  const isActiveGameRunning = isGameRunning(activeGame?.id);
  const {
    vanillaState,
    isRestoring: isRestoringVanilla,
    restoreMods,
  } = useVanillaLaunchState(activeGame?.id);
  const autoCloseLauncher = useAppStore((state) => state.autoCloseLauncher);
  const workspaceView = useAppStore((state) => state.workspaceView);
  const setWorkspaceView = useAppStore((state) => state.setWorkspaceView);
  const setSettingsTab = useAppStore((state) => state.setSettingsTab);
  const openLaunchSetup = useAppStore((state) => state.openLaunchSetup);
  const showConflictAction = workspaceView === 'mods';
  const { isLaunching, launchPhase, runLaunch } = useGuardedLaunch();
  const launchPhaseLabel = isLaunching && launchPhase ? LAUNCH_PHASE_LABELS[launchPhase] : null;
  const [randomizerOpen, setRandomizerOpen] = useState(false);
  const moreMenuTarget = useContext(LaunchMenuTargetContext);
  const { isPendingReload, isReloading, reloadBinding, dismissPendingReload, reloadGameNow } =
    useDeferredGameReload(activeGame?.id ?? null);
  const { settings } = useSettingsValue();
  const globalCustomTools = useMemo(
    () => (settings?.external_tools?.custom_tools ?? []).filter((tool) => tool.scope === 'global'),
    [settings?.external_tools?.custom_tools],
  );
  const renderPendingReload = (compact: boolean) => {
    if (!isPendingReload) return null;
    const label = t('layout:launch_bar.pending_reload_badge', {
      key: reloadBinding,
      defaultValue: `Pending ${reloadBinding}`,
    });
    return (
      <div
        className={
          compact
            ? 'badge badge-info badge-outline h-8 gap-1.5 px-2.5 text-xs font-medium'
            : 'flex min-h-9 w-full items-center gap-2 rounded-lg bg-info/10 px-2.5 text-xs text-info'
        }
        role="status"
        title={t('layout:launch_bar.pending_reload_hint', {
          key: reloadBinding,
          defaultValue: `Will send ${reloadBinding} automatically when game focuses`,
        })}
      >
        <RefreshCw size={compact ? 12 : 13} aria-hidden="true" />
        <span className={compact ? 'whitespace-nowrap' : 'truncate'}>{label}</span>
        <button
          type="button"
          className={
            compact
              ? 'btn btn-ghost btn-xs btn-circle h-4 w-4 min-h-0 p-0'
              : 'btn btn-ghost btn-xs btn-circle ml-auto h-5 w-5 min-h-0 p-0'
          }
          aria-label={t('common:action.dismiss', { defaultValue: 'Dismiss' })}
          onClick={() => void dismissPendingReload()}
        >
          <X size={11} />
        </button>
      </div>
    );
  };

  const conflictsIdleReady = useIdleReady(450, Boolean(activeGame?.id));
  const conflictsEnabled = workspaceView === 'mods' || conflictsIdleReady;
  const { data: conflicts } = useActiveConflicts({ enabled: conflictsEnabled });
  const ignoredConflictGroups = useIgnoredActiveModConflictGroupKeys({
    enabled: conflictsEnabled,
  });
  const ignoredGroupKeys = useMemo(
    () => new Set(ignoredConflictGroups.data ?? []),
    [ignoredConflictGroups.data],
  );
  const unresolvedConflicts = useMemo(
    () =>
      (conflicts ?? []).filter(
        (conflict) => !ignoredGroupKeys.has(buildConflictModSetKey(conflict.mod_paths)),
      ),
    [conflicts, ignoredGroupKeys],
  );
  const hasConflicts = (conflicts?.length ?? 0) > 0;

  const executeLaunch = (modeOverride?: LaunchMode) => {
    if (!activeGame) return;
    const skipAutoClose = shouldSkipAutoCloseAfterLaunch(activeGame, modeOverride);
    void runLaunch(async () => {
      if (modeOverride || skipAutoClose) {
        await launchConfiguredGame(activeGame.id, autoCloseLauncher, modeOverride, {
          skipAutoClose,
        });
      } else {
        await launchConfiguredGame(activeGame.id, autoCloseLauncher);
      }
      if (skipAutoClose) {
        toast.info(
          t('layout:launch_bar.loader_started_manual', {
            defaultValue: 'Loader started. Open your game manually.',
          }),
        );
      }
    });
  };

  const handleLaunch = (modeOverride?: LaunchMode) => {
    if (isLaunching || isActiveGameRunning || !activeGame) return;
    if (requiresGameExecutable(activeGame, modeOverride)) {
      const targetMode: LaunchMode = modeOverride ?? activeGame.launch_mode ?? 'standalone';
      if (typeof openLaunchSetup === 'function') {
        openLaunchSetup(activeGame.id, targetMode);
      } else {
        if (targetMode === 'standalone') {
          toast.info(
            t('layout:launch_bar.setup_direct_loader_first', {
              defaultValue: 'Configure Direct Loader (loader .exe) in Settings → Games first.',
            }),
          );
        } else if (targetMode === 'xxmi_managed') {
          toast.info(
            t('layout:launch_bar.setup_xxmi_first', {
              defaultValue: 'Configure XXMI Launcher path in Settings → Games first.',
            }),
          );
        }
        setSettingsTab('games');
        setWorkspaceView('settings');
      }
      return;
    }
    executeLaunch(modeOverride);
  };

  if (!activeGame) return null;

  const openConflicts = () => {
    openConflictModal();
  };

  return (
    <>
      <div className="flex items-center gap-2">
        {showConflictAction && hasConflicts && (
          <button
            type="button"
            className="btn btn-ghost btn-sm h-8 min-h-8 gap-1.5 px-2 text-warning transition-colors hover:bg-warning/10 focus-visible:outline focus-visible:outline-2 focus-visible:outline-warning focus-visible:outline-offset-2 active:translate-y-px"
            onClick={openConflicts}
            aria-label={`${t('layout:launch_bar.shared_hashes')}: ${unresolvedConflicts.length}`}
            title={t('layout:launch_bar.conflict_warning', { count: unresolvedConflicts.length })}
          >
            <AlertTriangle size={15} aria-hidden="true" />
            <span className="font-mono text-xs tabular-nums">{unresolvedConflicts.length}</span>
          </button>
        )}

        {renderPendingReload(true)}

        {launchPhaseLabel && (
          <span
            role="status"
            aria-live="polite"
            className="hidden text-xs text-base-content/60 sm:inline"
          >
            {launchPhaseLabel}
          </span>
        )}

        <div className="dropdown dropdown-end">
          <button
            type="button"
            tabIndex={0}
            className="btn btn-ghost btn-sm h-8 min-h-8 gap-1 px-2 text-xs font-medium"
            aria-label={t('layout:launch_bar.actions_menu', { defaultValue: 'Actions' })}
          >
            <span>{t('layout:launch_bar.actions_menu', { defaultValue: 'Actions' })}</span>
            <ChevronDown size={13} aria-hidden="true" />
          </button>
          <ul
            tabIndex={0}
            className="dropdown-content menu z-[var(--workspace-layer-popover)] mt-2 w-56 rounded-box border border-base-content/10 bg-base-100 p-1.5 shadow-sm"
          >
            <li>
              <button
                type="button"
                className="gap-2 text-xs"
                onClick={(event) => {
                  event.currentTarget.blur();
                  window.dispatchEvent(new CustomEvent('emmm:manual-sync-mods'));
                }}
              >
                <RefreshCw size={14} aria-hidden="true" />
                <span>{t('actions.refresh', { defaultValue: 'Sync mods from disk' })}</span>
              </button>
            </li>
            {workspaceView === 'mods' && (
              <li>
                <button
                  type="button"
                  className="gap-2 text-xs"
                  onClick={(event) => {
                    event.currentTarget.blur();
                    setRandomizerOpen(true);
                  }}
                >
                  <Shuffle size={14} aria-hidden="true" />
                  <span>{t('layout:launch_bar.randomizer')}</span>
                </button>
              </li>
            )}
            <li>
              <button
                type="button"
                className="gap-2 text-xs"
                disabled={isReloading}
                onClick={(event) => {
                  event.currentTarget.blur();
                  void reloadGameNow();
                }}
              >
                <RefreshCw
                  size={14}
                  className={isReloading ? 'animate-spin' : undefined}
                  aria-hidden="true"
                />
                <span>
                  {t('layout:launch_bar.reload_now_btn', {
                    key: reloadBinding,
                    defaultValue: `Reload (${reloadBinding})`,
                  })}
                </span>
              </button>
            </li>
            {globalCustomTools.length > 0 && (
              <>
                <li className="menu-title px-2 py-1 text-[10px] uppercase tracking-wide text-base-content/45">
                  {t('layout:launch_bar.custom_tools', { defaultValue: 'Custom tools' })}
                </li>
                {globalCustomTools.map((tool) => (
                  <li key={tool.id}>
                    <button
                      type="button"
                      className="gap-2 text-xs"
                      onClick={(event) => {
                        event.currentTarget.blur();
                        void commands
                          .runCustomExternalTool(activeGame.id, tool.id, null)
                          .then((res) => toast.info(res.tool_name))
                          .catch((error) => toast.error(formatAppError(error)));
                      }}
                    >
                      <Terminal size={13} aria-hidden="true" />
                      <span className="truncate">{tool.name}</span>
                    </button>
                  </li>
                ))}
              </>
            )}
          </ul>
        </div>

        <button
          type="button"
          className="btn btn-ghost btn-sm h-8 min-h-8 gap-1.5 border border-base-content/12 px-2.5 text-xs font-medium text-base-content/80 sm:hidden"
          onClick={() => void handleLaunch()}
          disabled={isLaunching || isActiveGameRunning}
        >
          {isLaunching ? (
            <span className="loading loading-spinner loading-xs" />
          ) : isActiveGameRunning ? (
            <span className="h-2 w-2 rounded-full bg-success" aria-hidden="true" />
          ) : (
            <Play size={11} fill="currentColor" aria-hidden="true" />
          )}
          {isLaunching
            ? t('layout:launch_bar.launching')
            : isActiveGameRunning
              ? t('layout:launch_bar.running', { defaultValue: 'Running' })
              : t('layout:launch_bar.play')}
        </button>
      </div>

      {moreMenuTarget &&
        createPortal(
          <div className="!block w-full min-w-0 max-w-full border-b border-base-content/10 px-2 pb-2">
            <span className="mb-1.5 block text-xs font-medium text-base-content/55">
              {t('layout:launch_bar.play')}
            </span>
            <div className="grid gap-1">
              {workspaceView === 'mods' && (
                <button
                  type="button"
                  className="flex min-h-9 w-full items-center gap-2 rounded-lg px-2.5 text-sm text-base-content/75 transition-colors hover:bg-base-content/10 hover:text-base-content"
                  onClick={(event) => {
                    event.currentTarget.blur();
                    setRandomizerOpen(true);
                  }}
                >
                  <Shuffle size={15} aria-hidden="true" />
                  {t('layout:launch_bar.randomizer')}
                </button>
              )}

              {showConflictAction && hasConflicts && (
                <button
                  type="button"
                  className="flex min-h-11 w-full items-center gap-2 rounded-lg px-2.5 text-sm text-warning transition-colors hover:bg-warning/10 focus-visible:outline focus-visible:outline-2 focus-visible:outline-warning focus-visible:outline-offset-2"
                  onClick={(event) => {
                    event.currentTarget.blur();
                    openConflicts();
                  }}
                >
                  <AlertTriangle size={15} aria-hidden="true" />
                  <span>{t('layout:launch_bar.conflicts')}</span>
                  <span className="ml-auto rounded-full bg-warning/10 px-1.5 font-mono text-xs tabular-nums">
                    {unresolvedConflicts.length}
                  </span>
                </button>
              )}

              {renderPendingReload(false)}

              {globalCustomTools.map((tool) => (
                <button
                  key={tool.id}
                  type="button"
                  className="flex min-h-9 w-full items-center gap-2 rounded-lg px-2.5 text-sm text-base-content/75 transition-colors hover:bg-base-content/10 hover:text-base-content"
                  onClick={(event) => {
                    event.currentTarget.blur();
                    void commands
                      .runCustomExternalTool(activeGame.id, tool.id, null)
                      .then((res) => toast.info(res.tool_name))
                      .catch((error) => toast.error(formatAppError(error)));
                  }}
                >
                  <Terminal size={15} aria-hidden="true" />
                  <span className="truncate">{tool.name}</span>
                </button>
              ))}

              <button
                type="button"
                className="flex min-h-9 w-full items-center gap-2 rounded-lg px-2.5 text-sm text-base-content/75 transition-colors hover:bg-base-content/10 hover:text-base-content disabled:opacity-50"
                disabled={isReloading}
                onClick={(event) => {
                  event.currentTarget.blur();
                  void reloadGameNow();
                }}
              >
                <RefreshCw
                  size={15}
                  className={isReloading ? 'animate-spin' : undefined}
                  aria-hidden="true"
                />
                <span>
                  {t('layout:launch_bar.reload_now_btn', {
                    key: reloadBinding,
                    defaultValue: `Reload (${reloadBinding})`,
                  })}
                </span>
              </button>

              <button
                type="button"
                className="btn btn-primary btn-sm mt-1 h-10 min-h-10 w-full gap-2 border-0 px-4 shadow-none"
                onClick={(event) => {
                  event.currentTarget.blur();
                  void handleLaunch();
                }}
                disabled={isLaunching}
              >
                {isLaunching ? (
                  <span className="loading loading-spinner loading-sm" />
                ) : (
                  <Play size={13} fill="currentColor" />
                )}
                {isLaunching ? t('layout:launch_bar.launching') : t('layout:launch_bar.play')}
              </button>

              {(() => {
                const alternateMode: LaunchMode =
                  activeGame.launch_mode === 'xxmi_managed' ? 'standalone' : 'xxmi_managed';
                if (!isLaunchModeConfigured(activeGame, alternateMode)) return null;
                return (
                  <button
                    type="button"
                    className="btn btn-ghost btn-sm h-9 min-h-9 w-full justify-start gap-2 text-xs text-base-content/75"
                    onClick={(event) => {
                      event.currentTarget.blur();
                      void handleLaunch(alternateMode);
                    }}
                    disabled={isLaunching}
                  >
                    <Play size={12} aria-hidden="true" />
                    <span>
                      {alternateMode === 'xxmi_managed'
                        ? t('layout:launch_bar.play_via_xxmi', {
                            defaultValue: 'Play via XXMI Launcher',
                          })
                        : t('layout:launch_bar.play_via_direct', {
                            defaultValue: 'Play via Direct Loader',
                          })}
                    </span>
                  </button>
                );
              })()}

              {vanillaState ? (
                <button
                  type="button"
                  className="btn btn-warning btn-outline btn-sm h-9 min-h-9 w-full justify-start gap-2 text-xs"
                  disabled={isRestoringVanilla}
                  onClick={(event) => {
                    event.currentTarget.blur();
                    void restoreMods()
                      .then((res) => {
                        toast.success(
                          t('layout:launch_bar.vanilla_restored', {
                            count: res.restored_count,
                            defaultValue: `Restored ${res.restored_count} mod(s).`,
                          }),
                        );
                      })
                      .catch((error) => toast.error(formatAppError(error)));
                  }}
                >
                  <RotateCcw
                    size={12}
                    className={isRestoringVanilla ? 'animate-spin' : undefined}
                    aria-hidden="true"
                  />
                  <span>
                    {t('layout:launch_bar.restore_vanilla_btn', { defaultValue: 'Restore Mods' })}
                  </span>
                </button>
              ) : (
                <button
                  type="button"
                  className="btn btn-ghost btn-sm h-9 min-h-9 w-full justify-start gap-2 text-xs text-base-content/75"
                  disabled={isLaunching || isActiveGameRunning}
                  onClick={(event) => {
                    event.currentTarget.blur();
                    if (requiresGameExecutable(activeGame)) {
                      const targetMode: LaunchMode = activeGame.launch_mode ?? 'standalone';
                      if (typeof openLaunchSetup === 'function') {
                        openLaunchSetup(activeGame.id, targetMode);
                      } else {
                        setSettingsTab('games');
                        setWorkspaceView('settings');
                      }
                      return;
                    }
                    void runLaunch(async () => {
                      await launchConfiguredGame(activeGame.id, autoCloseLauncher, undefined, {
                        skipAutoClose: true,
                        vanilla: true,
                      });
                      toast.info(
                        t('layout:launch_bar.vanilla_started', {
                          defaultValue: 'Vanilla launch started. Use Restore Mods when finished.',
                        }),
                      );
                    });
                  }}
                >
                  <ShieldOff size={12} aria-hidden="true" />
                  <span>
                    {t('layout:launch_bar.launch_vanilla', {
                      defaultValue: 'Launch Vanilla (No Mods)',
                    })}
                  </span>
                </button>
              )}
            </div>
          </div>,
          moreMenuTarget,
        )}

      <RandomizerModal
        open={randomizerOpen}
        onClose={() => setRandomizerOpen(false)}
        gameId={activeGame.id}
      />
    </>
  );
}
