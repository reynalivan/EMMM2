import { ChevronDown, Play, RotateCcw, Settings2, ShieldOff } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import {
  isLaunchModeConfigured,
  resolveStandaloneTarget,
  type GameConfig,
  type LaunchMode,
  type VanillaLaunchStateDto,
} from '@/entities/game';

interface PlaySplitButtonProps {
  game: GameConfig;
  isLaunching: boolean;
  isGameRunning: boolean;
  vanillaState?: VanillaLaunchStateDto | null;
  isRestoringVanilla?: boolean;
  onLaunch: (modeOverride?: LaunchMode) => void;
  onLaunchVanilla?: () => void;
  onRestoreVanilla?: () => void;
  onOpenLaunchSettings: () => void;
}

export function PlaySplitButton({
  game,
  isLaunching,
  isGameRunning,
  vanillaState = null,
  isRestoringVanilla = false,
  onLaunch,
  onLaunchVanilla,
  onRestoreVanilla,
  onOpenLaunchSettings,
}: PlaySplitButtonProps) {
  const { t } = useTranslation(['layout']);
  const primaryMode: LaunchMode = game.launch_mode ?? 'standalone';
  const xxmiConfigured = isLaunchModeConfigured(game, 'xxmi_managed');
  const standaloneConfigured = isLaunchModeConfigured(game, 'standalone');
  const standaloneTarget = resolveStandaloneTarget(game);

  const standaloneSubLabel =
    standaloneTarget === 'loader_only'
      ? t('launch_bar.direct_sub_loader_only', { defaultValue: 'Loader only (manual game start)' })
      : standaloneTarget === 'official_launcher'
        ? t('launch_bar.direct_sub_official', { defaultValue: 'Loader + official launcher' })
        : t('launch_bar.direct_sub_exe', { defaultValue: 'Loader + game executable' });

  const playLabel = isLaunching
    ? t('launch_bar.launching')
    : isGameRunning
      ? t('launch_bar.running', { defaultValue: 'Running' })
      : t('launch_bar.play');

  const primaryTitle =
    isLaunching || isGameRunning
      ? playLabel
      : primaryMode === 'xxmi_managed'
        ? t('launch_bar.play_via_xxmi', { defaultValue: 'Play via XXMI Launcher' })
        : t('launch_bar.play_via_direct', { defaultValue: 'Play via Direct Loader' });

  const disabled = isLaunching || isGameRunning;

  return (
    <div className="inline-flex items-center gap-1">
      {vanillaState && onRestoreVanilla && (
        <button
          type="button"
          onClick={onRestoreVanilla}
          disabled={isRestoringVanilla}
          title={t('launch_bar.restore_vanilla_hint', {
            count: vanillaState.disabled_mod_count,
            defaultValue: `Restore ${vanillaState.disabled_mod_count} mod(s) disabled for vanilla run`,
          })}
          className="inline-flex h-6 cursor-pointer items-center gap-1 rounded-md border border-warning/35 bg-warning/10 px-2 text-[11px] font-medium text-warning transition-colors hover:bg-warning/20 disabled:opacity-60"
        >
          <RotateCcw
            size={11}
            className={isRestoringVanilla ? 'animate-spin' : undefined}
            aria-hidden="true"
          />
          <span>{t('launch_bar.restore_vanilla_btn', { defaultValue: 'Restore Mods' })}</span>
        </button>
      )}
      <div className="inline-flex items-center">
        <button
          type="button"
          onClick={() => onLaunch()}
          disabled={disabled}
          aria-label={playLabel}
          title={primaryTitle}
          className="inline-flex h-6 cursor-pointer items-center gap-1 rounded-l-md px-2 text-xs font-medium text-base-content/80 transition-[background-color,color] duration-150 hover:bg-base-content/10 hover:text-base-content disabled:cursor-not-allowed disabled:opacity-70"
        >
          {isLaunching ? (
            <span className="loading loading-spinner loading-xs" />
          ) : isGameRunning ? (
            <span className="h-2 w-2 rounded-full bg-success" aria-hidden="true" />
          ) : (
            <Play size={11} fill="currentColor" aria-hidden="true" />
          )}
          <span>{playLabel}</span>
        </button>

        <div className="dropdown dropdown-end">
          <button
            type="button"
            tabIndex={0}
            disabled={disabled}
            aria-label={t('launch_bar.launch_options', { defaultValue: 'Launch options' })}
            title={t('launch_bar.launch_options', { defaultValue: 'Launch options' })}
            className="inline-flex h-6 w-5 cursor-pointer items-center justify-center rounded-r-md text-base-content/60 transition-[background-color,color] duration-150 hover:bg-base-content/10 hover:text-base-content disabled:cursor-not-allowed disabled:opacity-50"
          >
            <ChevronDown size={11} aria-hidden="true" />
          </button>
          <ul
            tabIndex={0}
            className="dropdown-content menu z-[var(--workspace-layer-popover)] mt-2 w-60 rounded-box border border-base-content/10 bg-base-100 p-1.5 shadow-sm"
          >
            <li>
              <button
                type="button"
                className="flex flex-col items-start gap-0.5 py-1.5 text-left"
                onClick={(event) => {
                  event.currentTarget.blur();
                  onLaunch('xxmi_managed');
                }}
              >
                <span className="flex w-full items-center justify-between gap-2 text-xs font-medium">
                  <span>{t('launch_bar.mode_xxmi', { defaultValue: 'XXMI Launcher' })}</span>
                  {primaryMode === 'xxmi_managed' && (
                    <span className="badge badge-ghost badge-xs">
                      {t('launch_bar.default_badge', { defaultValue: 'Default' })}
                    </span>
                  )}
                </span>
                <span className="text-[11px] text-base-content/55">
                  {xxmiConfigured
                    ? t('launch_bar.xxmi_sub_ready', { defaultValue: 'Managed by XXMI' })
                    : t('launch_bar.not_configured', { defaultValue: 'Not configured' })}
                </span>
              </button>
            </li>

            <li>
              <button
                type="button"
                className="flex flex-col items-start gap-0.5 py-1.5 text-left"
                onClick={(event) => {
                  event.currentTarget.blur();
                  onLaunch('standalone');
                }}
              >
                <span className="flex w-full items-center justify-between gap-2 text-xs font-medium">
                  <span>{t('launch_bar.mode_direct', { defaultValue: 'Direct Loader' })}</span>
                  {primaryMode === 'standalone' && (
                    <span className="badge badge-ghost badge-xs">
                      {t('launch_bar.default_badge', { defaultValue: 'Default' })}
                    </span>
                  )}
                </span>
                <span className="text-[11px] text-base-content/55">
                  {standaloneConfigured
                    ? standaloneSubLabel
                    : t('launch_bar.not_configured', { defaultValue: 'Not configured' })}
                </span>
              </button>
            </li>

            <li className="my-1 border-t border-base-content/10" aria-hidden="true" />

            {onLaunchVanilla && (
              <li>
                <button
                  type="button"
                  disabled={Boolean(vanillaState)}
                  className="flex flex-col items-start gap-0.5 py-1.5 text-left disabled:opacity-50"
                  onClick={(event) => {
                    event.currentTarget.blur();
                    onLaunchVanilla();
                  }}
                >
                  <span className="flex items-center gap-1.5 text-xs font-medium">
                    <ShieldOff size={13} aria-hidden="true" />
                    <span>
                      {t('launch_bar.launch_vanilla', { defaultValue: 'Launch Vanilla (No Mods)' })}
                    </span>
                  </span>
                  <span className="text-[11px] text-base-content/55">
                    {vanillaState
                      ? t('launch_bar.vanilla_active_hint', {
                          defaultValue: 'Vanilla run active — restore mods first',
                        })
                      : t('launch_bar.vanilla_sub', {
                          defaultValue: 'Temporarily disables mods for this run',
                        })}
                  </span>
                </button>
              </li>
            )}

            <li>
              <button
                type="button"
                className="gap-2 text-xs text-base-content/75"
                onClick={(event) => {
                  event.currentTarget.blur();
                  onOpenLaunchSettings();
                }}
              >
                <Settings2 size={13} aria-hidden="true" />
                <span>{t('launch_bar.launch_settings', { defaultValue: 'Launch settings…' })}</span>
              </button>
            </li>
          </ul>
        </div>
      </div>
    </div>
  );
}
