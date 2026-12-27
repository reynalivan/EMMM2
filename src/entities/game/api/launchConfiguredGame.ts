import { commands } from '@/shared/api/tauri/bindings';
import type { GameConfig, LaunchMode, StandaloneLaunchTarget } from '../model/game';

type LaunchConfiguration = Partial<
  Pick<
    GameConfig,
    | 'game_exe'
    | 'launch_mode'
    | 'xxmi_launcher_exe'
    | 'loader_exe'
    | 'standalone_launch_target'
    | 'official_launcher_exe'
  >
>;

export function resolveStandaloneTarget(
  game: Pick<GameConfig, 'standalone_launch_target'>,
): StandaloneLaunchTarget {
  return game.standalone_launch_target ?? 'direct_exe';
}

export function isLaunchModeConfigured(game: LaunchConfiguration, mode: LaunchMode): boolean {
  if (mode === 'xxmi_managed') {
    return Boolean(game.xxmi_launcher_exe?.trim());
  }
  const hasLoader = Boolean(game.loader_exe?.trim());
  const target = resolveStandaloneTarget(game);
  if (target === 'loader_only') {
    return hasLoader;
  }
  if (target === 'official_launcher') {
    return hasLoader && Boolean(game.official_launcher_exe?.trim());
  }
  return hasLoader && Boolean(game.game_exe?.trim());
}

/**
 * XXMI starts the selected importer through its own launcher.
 * Selecting Direct Loader explicitly (`modeOverride === 'standalone'`) requires a configured
 * `loader_exe` plus the chosen launch target so Play never silently skips the loader.
 */
export function requiresGameExecutable(
  game: LaunchConfiguration,
  modeOverride?: LaunchMode,
): boolean {
  const effectiveMode = modeOverride ?? game.launch_mode ?? 'standalone';
  if (effectiveMode === 'xxmi_managed') {
    return modeOverride === 'xxmi_managed' && !game.xxmi_launcher_exe?.trim();
  }
  if (modeOverride === 'standalone') {
    return !isLaunchModeConfigured(game, 'standalone');
  }
  const target = resolveStandaloneTarget(game);
  if (target === 'loader_only') {
    return !game.loader_exe?.trim();
  }
  if (target === 'official_launcher') {
    return !game.official_launcher_exe?.trim();
  }
  return !game.game_exe?.trim();
}

export function shouldSkipAutoCloseAfterLaunch(
  game: Pick<GameConfig, 'launch_mode' | 'standalone_launch_target'>,
  modeOverride?: LaunchMode,
): boolean {
  const effectiveMode = modeOverride ?? game.launch_mode ?? 'standalone';
  return effectiveMode === 'standalone' && resolveStandaloneTarget(game) === 'loader_only';
}

export async function launchConfiguredGame(
  gameId: string,
  closeAfterLaunch: boolean,
  modeOverride?: LaunchMode,
  options?: { skipAutoClose?: boolean; vanilla?: boolean },
): Promise<void> {
  if (options?.vanilla) {
    await commands.launchGameVanilla(gameId, modeOverride ?? null);
  } else if (modeOverride) {
    await commands.launchGameWithMode(gameId, modeOverride);
  } else {
    await commands.launchGame(gameId);
  }

  if (closeAfterLaunch && !options?.skipAutoClose) {
    await commands.exitApp();
  }
}
