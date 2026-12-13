import { browser, $, expect } from '@wdio/globals';
import { createMockGame, removeMockGame, type MockGame } from '../support/fixtures.js';

describe('Game Management (req-02)', () => {
  let game: MockGame;

  before(async () => {
    game = await createMockGame('Mock_Game');
  });

  after(async () => {
    await removeMockGame(game);
  });

  it('TC-02-05: Manual Add Game (Settings) & Launch', async () => {
    await browser.url('http://tauri.localhost/');

    // Always seed a persisted game rather than branching on what the previous
    // spec left behind: without one, AppRouter parks on /welcome and the App
    // Menu never mounts. `add_game_manual` alone does not persist — only
    // `save_onboarding_games` writes to settings.
    await browser.executeAsync(async (gamePath, done) => {
      interface TauriWindow extends Window {
        __TAURI__: {
          core: {
            invoke: (cmd: string, args?: Record<string, unknown>) => Promise<unknown>;
          };
        };
      }
      const { invoke } = (window as unknown as TauriWindow).__TAURI__.core;
      try {
        const res = await invoke('add_game_manual', { gameType: 'GIMI', path: gamePath });
        await invoke('save_onboarding_games', { games: [res] });
      } catch {
        // Already registered from an earlier run — the dashboard is reachable either way.
      }
      done();
    }, game.root);

    await browser.url('http://tauri.localhost/');

    // Navigate to Settings
    const appMenuBtn = await $('button[title="App Menu"]');
    await appMenuBtn.waitForClickable({ timeout: 20000 });
    await appMenuBtn.click();

    const settingsMenu = await $('[data-testid="nav-settings"]');
    await settingsMenu.waitForClickable({ timeout: 2000 });
    await settingsMenu.click();
    await settingsMenu.waitForDisplayed({ reverse: true, timeout: 5000 });
    await $('[data-testid="settings-page"]').waitForDisplayed({ timeout: 10000 });
    const gamesTab = await $('[data-testid="settings-tab-games"]');
    await gamesTab.waitForClickable({ timeout: 10000 });
    await gamesTab.click();

    // Both the tab action and the modal submit read "Add Game", and each carries
    // an icon so their text nodes are not exact matches — target the testids.
    const addGameBtn = await $('[data-testid="games-add"]');
    await addGameBtn.waitForDisplayed({ timeout: 10000 });
    await addGameBtn.waitForEnabled({ timeout: 10000 });
    await addGameBtn.click();

    // Fill out the modal
    const nameInput = await $('input[placeholder="e.g. Genshin Impact"]');
    await nameInput.waitForDisplayed({ timeout: 2000 });
    await nameInput.setValue('Test Mock E2E Game');

    const modPathInput = await $('input[placeholder="C:/Games/Genshin Impact/Mods"]');
    await modPathInput.setValue(game.modsPath);

    const exeInput = await $('input[placeholder="C:/Games/Genshin Impact/GenshinImpact.exe"]');
    await exeInput.setValue(game.exePath);

    // Submit Game
    const submitBtn = await $('[data-testid="game-form-submit"]');
    await submitBtn.waitForClickable({ timeout: 5000 });
    await submitBtn.click();

    // Assert that the game was added to the games list
    const gameCard = await $('h3*=Test Mock E2E Game');
    await gameCard.waitForExist({ timeout: 10000 });
    await expect(gameCard).toBeExisting();

    // Launching is deliberately NOT driven here: Quick Play spawns the real
    // 3DMigoto loader process, which is on the [manual-smoke] list.
  });
});
