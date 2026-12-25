import { $, $$, browser, expect } from '@wdio/globals';
import fs from 'node:fs/promises';
import path from 'node:path';
import {
  addMockMod,
  createMockGame,
  pathExists,
  scheduleMockGameRemoval,
  type MockGame,
} from '../support/fixtures.js';
import { APP_URL, gotoWorkspaceView, seedGameAndOpenDashboard } from '../support/app.js';
import { createObject, reconcile } from '../support/data.js';
import { invokeInApp } from '../support/ipc.js';

/**
 * Plan 022 — Offline WIP desktop flow coverage:
 * 1) Maintenance Disable All Mods + Clean Empty Folders refreshing Explorer UI cleanly.
 * 2) Cold Storage manual compress -> native restart -> restore round-trip.
 */
describe('Phase 10 — Maintenance Disable/Clean & Cold Storage Round-Trip', () => {
  let game: MockGame;
  let gameId: string;
  let emptyModDir: string;

  before(async () => {
    game = await createMockGame('Phase10Wip');
    gameId = await seedGameAndOpenDashboard(game);
    await createObject(gameId, 'MaintObj');
    await addMockMod(game, 'MaintObj', 'ActiveSkin');

    emptyModDir = path.join(game.modsPath, 'MaintObj', 'EmptyLeftover');
    await fs.mkdir(emptyModDir, { recursive: true });
    await reconcile(gameId);
  });

  after(() => {
    if (game) scheduleMockGameRemoval(game);
  });

  it('disables all active mods and cleans empty folders without requiring reload', async () => {
    await gotoWorkspaceView('settings');
    const maintTab = await $('[data-testid="settings-tab-maintenance"]');
    await maintTab.waitForClickable({ timeout: 5000 });
    await maintTab.click();

    const disableAllTrigger = await $('button=Disable All Mods');
    await disableAllTrigger.waitForClickable({ timeout: 5000 });
    await disableAllTrigger.click();

    const confirmDisableBtn = await $('dialog[open] button.btn-warning');
    await confirmDisableBtn.waitForClickable({ timeout: 5000 });
    await confirmDisableBtn.click();

    await browser.waitUntil(
      async () => pathExists(path.join(game.modsPath, 'MaintObj', 'DISABLED ActiveSkin')),
      {
        timeout: 15_000,
        timeoutMsg: 'Disable All Mods did not rename ActiveSkin to DISABLED ActiveSkin on disk',
      },
    );

    const scanEmptyBtn = await $('button=Scan Empty Folders');
    await scanEmptyBtn.waitForClickable({ timeout: 5000 });
    await scanEmptyBtn.click();

    const confirmCleanBtn = await $('dialog[open] button.btn-error');
    await confirmCleanBtn.waitForClickable({ timeout: 5000 });
    await confirmCleanBtn.click();

    await browser.waitUntil(async () => !(await pathExists(emptyModDir)), {
      timeout: 15_000,
      timeoutMsg: 'Clean Empty Folders did not remove EmptyLeftover from disk',
    });

    await gotoWorkspaceView('mods');
    const objItem = await $('[role="button"]*=MaintObj');
    await objItem.waitForClickable({ timeout: 10_000 });
    await objItem.click();

    const disabledCard = await $('[role="gridcell"]*=ActiveSkin');
    await disabledCard.waitForDisplayed({ timeout: 10_000 });
    expect((await disabledCard.getAttribute('aria-label'))?.toLowerCase()).toContain('disabled');
  });

  it('archives disabled mod into Cold Storage, survives restart, and restores cleanly', async () => {
    await gotoWorkspaceView('storage-optimizer');
    const coldTabBtn = await $('button=Cold Storage');
    await coldTabBtn.waitForClickable({ timeout: 5000 });
    await coldTabBtn.click();

    // Select 0-day idle filter in UI so freshly disabled fixture appears immediately.
    const idleSelect = await $('select[aria-label="Minimum idle days"]');
    await idleSelect.waitForExist({ timeout: 5000 });
    await idleSelect.selectByAttribute('value', '0');

    const candidateCheck = await $(
      '[aria-label="Disabled Mods Ready to Archive"] input[type="checkbox"]',
    );
    await candidateCheck.waitForClickable({ timeout: 10_000 });
    await candidateCheck.click();

    const archiveBtn = await $('//button[contains(normalize-space(.), "Archive (")]');
    await archiveBtn.scrollIntoView({ block: 'center' });
    await browser.waitUntil(() => archiveBtn.isEnabled(), {
      timeout: 5000,
      timeoutMsg: 'Archive button stayed disabled after selecting Cold Storage candidate',
    });
    await archiveBtn.click();

    const observedAlerts: string[] = [];
    try {
      await browser.waitUntil(
        async () => {
          for (const el of await $$('[role="alert"], [role="status"]')) {
            const text = (await el.getText()).trim();
            if (text && !observedAlerts.includes(text)) {
              observedAlerts.push(text);
            }
          }
          return !(await pathExists(path.join(game.modsPath, 'MaintObj', 'DISABLED ActiveSkin')));
        },
        {
          timeout: 20_000,
          timeoutMsg: 'Cold Storage compress did not remove live DISABLED ActiveSkin directory',
        },
      );
    } catch (error) {
      throw new Error(`${String(error)}; alerts=${JSON.stringify(observedAlerts)}`, {
        cause: error,
      });
    }

    const restoreBtnBeforeRestart = await $('button=Restore');
    await restoreBtnBeforeRestart.waitForDisplayed({ timeout: 10_000 });

    // Full native restart proves archive state persists across sessions.
    await browser.reloadSession();
    await browser.url(APP_URL);
    await $('[data-testid="dashboard-layout"]').waitForExist({ timeout: 25_000 });
    await invokeInApp('discard_pending_crash_report').catch(() => undefined);
    const crashDialog = await $('dialog[aria-labelledby="crash-report-title"][open]');
    if (await crashDialog.isDisplayed().catch(() => false)) {
      await $('dialog[aria-labelledby="crash-report-title"][open] button.btn-ghost').click();
      await crashDialog.waitForDisplayed({ reverse: true, timeout: 5000 });
    }

    await gotoWorkspaceView('storage-optimizer');
    const coldTabAfter = await $('button=Cold Storage');
    await coldTabAfter.waitForClickable({ timeout: 5000 });
    await coldTabAfter.click();

    const restoreBtn = await $('button=Restore');
    await restoreBtn.waitForClickable({ timeout: 10_000 });
    await restoreBtn.click();

    const restoreAlerts: string[] = [];
    try {
      await browser.waitUntil(
        async () => {
          for (const el of await $$('[role="alert"], [role="status"]')) {
            const text = (await el.getText()).trim();
            if (text && !restoreAlerts.includes(text)) {
              restoreAlerts.push(text);
            }
          }
          return pathExists(path.join(game.modsPath, 'MaintObj', 'DISABLED ActiveSkin'));
        },
        {
          timeout: 20_000,
          timeoutMsg: 'Cold Storage Restore did not restore DISABLED ActiveSkin to disk',
        },
      );
    } catch (error) {
      const maintEntries = await fs
        .readdir(path.join(game.modsPath, 'MaintObj'))
        .catch(() => [] as string[]);
      const coldEntries = await fs
        .readdir(path.join(game.modsPath, '.emmm-cold'))
        .catch(() => [] as string[]);
      throw new Error(
        `${String(error)}; alerts=${JSON.stringify(restoreAlerts)}; maint=${JSON.stringify(maintEntries)}; cold=${JSON.stringify(coldEntries)}`,
        { cause: error },
      );
    }
  });
});
