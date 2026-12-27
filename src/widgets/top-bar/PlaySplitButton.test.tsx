import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import type { GameConfig } from '@/entities/game';
import { PlaySplitButton } from './PlaySplitButton';

vi.mock('react-i18next', () => ({
  initReactI18next: { type: '3rdParty', init: vi.fn() },
  useTranslation: () => ({
    t: (_key: string, opts?: { defaultValue?: string }) => opts?.defaultValue ?? _key,
  }),
}));

const baseGame: GameConfig = {
  id: 'game-1',
  name: 'Genshin',
  game_type: 0,
  mod_path: 'E:/XXMI/GIMI/Mods',
  launch_mode: 'xxmi_managed',
  xxmi_launcher_exe: 'E:/XXMI/Resources/Bin/XXMI Launcher.exe',
  loader_exe: 'E:/Standalone/3DMigoto Loader.exe',
  game_exe: 'D:/Games/GenshinImpact.exe',
  launch_args: null,
  standalone_launch_target: 'loader_only',
  official_launcher_exe: null,
};

describe('PlaySplitButton', () => {
  it('invokes primary launch on Play click and mode overrides from dropdown', () => {
    const onLaunch = vi.fn();
    const onLaunchVanilla = vi.fn();
    const onOpenLaunchSettings = vi.fn();

    render(
      <PlaySplitButton
        game={baseGame}
        isLaunching={false}
        isGameRunning={false}
        onLaunch={onLaunch}
        onLaunchVanilla={onLaunchVanilla}
        onOpenLaunchSettings={onOpenLaunchSettings}
      />,
    );

    fireEvent.click(screen.getByRole('button', { name: 'launch_bar.play' }));
    expect(onLaunch).toHaveBeenCalledWith();

    fireEvent.click(screen.getByRole('button', { name: /Direct Loader/i }));
    expect(onLaunch).toHaveBeenCalledWith('standalone');

    fireEvent.click(screen.getByRole('button', { name: /XXMI Launcher/i }));
    expect(onLaunch).toHaveBeenCalledWith('xxmi_managed');

    fireEvent.click(screen.getByRole('button', { name: /Launch Vanilla/i }));
    expect(onLaunchVanilla).toHaveBeenCalledOnce();

    fireEvent.click(screen.getByRole('button', { name: /Launch settings/i }));
    expect(onOpenLaunchSettings).toHaveBeenCalledOnce();
  });

  it('shows Restore Mods pill and disables Launch Vanilla when a vanilla run is active', () => {
    const onRestoreVanilla = vi.fn();

    render(
      <PlaySplitButton
        game={baseGame}
        isLaunching={false}
        isGameRunning={false}
        vanillaState={{
          game_id: 'game-1',
          status: 'active_run',
          disabled_mod_count: 5,
          started_at: '2026-12-26T00:00:00Z',
        }}
        onLaunch={vi.fn()}
        onLaunchVanilla={vi.fn()}
        onRestoreVanilla={onRestoreVanilla}
        onOpenLaunchSettings={vi.fn()}
      />,
    );

    const restoreBtn = screen.getByRole('button', { name: /^Restore Mods$/i });
    fireEvent.click(restoreBtn);
    expect(onRestoreVanilla).toHaveBeenCalledOnce();

    const vanillaBtn = screen.getByRole('button', { name: /Launch Vanilla/i });
    expect(vanillaBtn).toBeDisabled();
  });
});
