import { beforeEach, describe, expect, it, vi } from 'vitest';
import {
  isLaunchModeConfigured,
  launchConfiguredGame,
  requiresGameExecutable,
  shouldSkipAutoCloseAfterLaunch,
} from './launchConfiguredGame';
import { commands } from '@/shared/api/tauri/bindings';

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    launchGame: vi.fn(),
    launchGameWithMode: vi.fn(),
    exitApp: vi.fn(),
  },
}));

describe('requiresGameExecutable', () => {
  it.each([null, '', '   '])('requires an executable for standalone launch: %s', (game_exe) => {
    expect(requiresGameExecutable({ launch_mode: 'standalone', game_exe })).toBe(true);
    expect(requiresGameExecutable({ game_exe })).toBe(true);
  });

  it('accepts a configured standalone executable', () => {
    expect(
      requiresGameExecutable({ launch_mode: 'standalone', game_exe: 'C:/Games/Game.exe' }),
    ).toBe(false);
  });

  it('allows XXMI-managed launch without a game executable', () => {
    expect(requiresGameExecutable({ launch_mode: 'xxmi_managed', game_exe: null })).toBe(false);
  });

  it('evaluates loader_only and official_launcher standalone targets accurately', () => {
    expect(
      requiresGameExecutable({
        launch_mode: 'standalone',
        standalone_launch_target: 'loader_only',
        game_exe: null,
        loader_exe: 'C:/Loader/3DMigoto Loader.exe',
      }),
    ).toBe(false);
    expect(
      requiresGameExecutable({
        launch_mode: 'standalone',
        standalone_launch_target: 'loader_only',
        game_exe: 'C:/Games/Game.exe',
        loader_exe: null,
      }),
    ).toBe(true);
    expect(
      requiresGameExecutable({
        launch_mode: 'standalone',
        standalone_launch_target: 'official_launcher',
        game_exe: null,
        official_launcher_exe: 'D:/Games/HoYoPlay/launcher.exe',
      }),
    ).toBe(false);
  });

  it('requires loader_exe when explicitly overriding to Direct Loader even if game_exe is set', () => {
    const xxmiGame = {
      launch_mode: 'xxmi_managed' as const,
      xxmi_launcher_exe: 'E:/XXMI/XXMI Launcher.exe',
      game_exe: 'D:/Games/GenshinImpact.exe',
      loader_exe: null,
      standalone_launch_target: 'direct_exe' as const,
    };
    expect(isLaunchModeConfigured(xxmiGame, 'standalone')).toBe(false);
    expect(requiresGameExecutable(xxmiGame, 'standalone')).toBe(true);

    const officialMissingLoader = {
      ...xxmiGame,
      standalone_launch_target: 'official_launcher' as const,
      official_launcher_exe: 'D:/Games/HoYoPlay/launcher.exe',
    };
    expect(isLaunchModeConfigured(officialMissingLoader, 'standalone')).toBe(false);
    expect(requiresGameExecutable(officialMissingLoader, 'standalone')).toBe(true);

    const configuredDirect = {
      ...xxmiGame,
      loader_exe: 'E:/Standalone/3DMigoto Loader.exe',
    };
    expect(isLaunchModeConfigured(configuredDirect, 'standalone')).toBe(true);
    expect(requiresGameExecutable(configuredDirect, 'standalone')).toBe(false);
  });

  it('checks modeOverride configuration for XXMI vs Direct Loader', () => {
    const game = {
      launch_mode: 'xxmi_managed' as const,
      xxmi_launcher_exe: 'E:/XXMI/XXMI Launcher.exe',
      game_exe: null,
      loader_exe: 'E:/Standalone/3DMigoto Loader.exe',
      standalone_launch_target: 'loader_only' as const,
    };
    expect(isLaunchModeConfigured(game, 'xxmi_managed')).toBe(true);
    expect(isLaunchModeConfigured(game, 'standalone')).toBe(true);
    expect(requiresGameExecutable(game, 'standalone')).toBe(false);
    expect(shouldSkipAutoCloseAfterLaunch(game, 'standalone')).toBe(true);
    expect(shouldSkipAutoCloseAfterLaunch(game, 'xxmi_managed')).toBe(false);
  });
});

describe('launchConfiguredGame', () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it('exits only after a successful launch when auto-close is enabled', async () => {
    await launchConfiguredGame('game-1', true);

    expect(commands.launchGame).toHaveBeenCalledWith('game-1');
    expect(commands.exitApp).toHaveBeenCalledOnce();
  });

  it('uses launchGameWithMode when modeOverride is provided and respects skipAutoClose', async () => {
    await launchConfiguredGame('game-1', true, 'standalone', { skipAutoClose: true });

    expect(commands.launchGameWithMode).toHaveBeenCalledWith('game-1', 'standalone');
    expect(commands.exitApp).not.toHaveBeenCalled();
  });

  it('does not exit when launching fails', async () => {
    vi.mocked(commands.launchGame).mockRejectedValueOnce(new Error('Launch failed'));

    await expect(launchConfiguredGame('game-1', true)).rejects.toThrow('Launch failed');

    expect(commands.exitApp).not.toHaveBeenCalled();
  });
});
