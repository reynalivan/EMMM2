import { $, browser, expect } from '@wdio/globals';
import fs from 'node:fs/promises';
import path from 'node:path';
import type { ChainablePromiseElement } from 'webdriverio';
import {
  addMockMod,
  createMockGame,
  pathExists,
  scheduleMockGameRemoval,
  type MockGame,
} from '../support/fixtures.js';
import { gotoWorkspaceView, seedGameAndOpenDashboard } from '../support/app.js';
import { createObject, getObjects, reconcile } from '../support/data.js';
import { invokeInApp } from '../support/ipc.js';
import { clickWhenClickable, waitForVisibleElement, xpathText } from '../support/ui.js';

const IDENTIFIER = 'com.reynalivan.emmm.e2e';
const UI_TIMEOUT = 15_000;
const OBJECT_NAME = 'MergerSmoke';
const DUMP_NAME = 'FrameAnalysis-20261220-000000';

async function openMaintenanceTab(): Promise<void> {
  await gotoWorkspaceView('settings');
  await clickWhenClickable('[data-testid="settings-tab-maintenance"]', UI_TIMEOUT);
}

async function expandRuntimeAndModTools(): Promise<ChainablePromiseElement> {
  const details = await $(
    '//details[./summary[contains(normalize-space(.),"Runtime & Mod Tools")]]',
  );
  await details.waitForDisplayed({ timeout: UI_TIMEOUT });
  if ((await details.getAttribute('open')) === null) {
    await (await details.$('summary')).click();
  }
  await browser.waitUntil(async () => (await details.getAttribute('open')) !== null, {
    timeout: UI_TIMEOUT,
    timeoutMsg: 'Runtime & Mod Tools details section did not expand',
  });
  return details;
}

async function card(name: string): Promise<ChainablePromiseElement> {
  const item = await $(
    `//*[@data-testid="folder-grid"]//*[@role="gridcell"][.//h3[@title=${xpathText(name)}]]`,
  );
  await item.waitForDisplayed({ timeout: UI_TIMEOUT });
  return item;
}

async function selectCard(name: string): Promise<void> {
  const item = await card(name);
  await item.moveTo();
  const checkbox = await item.$('input[type="checkbox"]:not([aria-label])');
  await checkbox.waitForClickable({ timeout: UI_TIMEOUT });
  await checkbox.click();
  await expect(checkbox).toBeChecked();
}

describe('Runtime tools, frame dump confirm dialog, and bulk mod merger — native UI/IPC', () => {
  let game: MockGame;
  let gameId = '';
  let objectId = '';
  let dumpDir = '';

  before(async () => {
    if ((await invokeInApp<string>('plugin:app|identifier')) !== IDENTIFIER) {
      throw new Error('Runtime tools smoke spec requires the private fixture app');
    }
    game = await createMockGame('RuntimeToolsSmoke');
    await fs.writeFile(
      path.join(game.root, 'Core', 'Debugger.ini'),
      '[Constants]\nglobal $debug = 0\n',
    );
    dumpDir = path.join(game.root, DUMP_NAME);
    await fs.mkdir(dumpDir, { recursive: true });
    await fs.writeFile(
      path.join(dumpDir, '000001-vb0=1234abcd.txt'),
      'stride: 40\nvertex count: 3\n',
    );

    gameId = await seedGameAndOpenDashboard(game);
    await createObject(gameId, OBJECT_NAME, 'Character');
    for (const [modName, hash] of [
      ['MergeA', 'aaaa1111'],
      ['MergeB', 'bbbb2222'],
    ] as const) {
      const folder = await addMockMod(game, OBJECT_NAME, modName);
      await fs.writeFile(
        path.join(folder, 'mod.ini'),
        `[TextureOverride${modName}]\nhash = ${hash}\n`,
      );
    }
    await reconcile(gameId);
    const objects = await getObjects(gameId);
    const found = objects.find((entry) => entry.name === OBJECT_NAME);
    if (!found) {
      throw new Error(`Missing seeded object ${OBJECT_NAME}`);
    }
    objectId = found.id;
  });

  after(() => {
    scheduleMockGameRemoval(game);
  });

  it('expands Runtime & Mod Tools and inspects runtime libraries', async () => {
    await openMaintenanceTab();
    const details = await expandRuntimeAndModTools();
    await (await details.$('button=Inspect Runtime')).click();
    const healthyOrStatus = await waitForVisibleElement(
      '#runtime-libraries-heading',
      UI_TIMEOUT,
      'Runtime Libraries section did not render',
    );
    await expect(healthyOrStatus).toBeDisplayed();
    await browser.waitUntil(
      async () =>
        (await details.$('button=Disable Debugger.ini').isDisplayed()) ||
        (await details.$('button=Enable Debugger.ini').isDisplayed()) ||
        (await details.$('p=No runtime library conflicts detected.').isDisplayed()),
      {
        timeout: UI_TIMEOUT,
        timeoutMsg: 'Inspect Runtime did not settle on status output',
      },
    );
  });

  it('lists frame dumps and requires confirmation dialog before deleting', async () => {
    await openMaintenanceTab();
    const details = await expandRuntimeAndModTools();
    await (await details.$('button=List Dumps')).click();
    const dumpRow = await details.$(`//li[.//p[normalize-space(.)=${xpathText(DUMP_NAME)}]]`);
    await dumpRow.waitForDisplayed({ timeout: UI_TIMEOUT });

    await (await dumpRow.$('button=Clean')).click();
    const dialog = await waitForVisibleElement(
      '//dialog[@open][.//h3[normalize-space(.)="Clean Frame Dump?"]]',
      UI_TIMEOUT,
      'Frame dump confirmation dialog did not open',
    );
    await expect(dialog).toHaveText(expect.stringContaining(DUMP_NAME));

    await (await dialog.$('button=Cancel')).click();
    await dialog.waitForDisplayed({ reverse: true, timeout: UI_TIMEOUT });
    expect(await pathExists(dumpDir)).toBe(true);
  });

  it('opens Visual Mod Merger modal prefilled from BulkActionBar selection', async () => {
    await gotoWorkspaceView('mods');
    await clickWhenClickable(`[data-object-id="${objectId}"]`, UI_TIMEOUT);
    await $('[data-testid="folder-grid"]').waitForDisplayed({ timeout: UI_TIMEOUT });

    await selectCard('MergeA');
    await selectCard('MergeB');

    const bulkBar = await $('.bulk-action-bar--floating');
    await bulkBar.waitForDisplayed({ timeout: UI_TIMEOUT });
    await (await bulkBar.$('button[aria-label="More actions"]')).click();
    await (await bulkBar.$('button=Merge Selected Mods…')).click();

    const dialog = await waitForVisibleElement(
      '//dialog[@open][.//h3[normalize-space(.)="Visual Mod Merger"]]',
      UI_TIMEOUT,
      'Visual Mod Merger modal did not open from BulkActionBar',
    );
    const textarea = await dialog.$('textarea');
    await expect(textarea).toHaveValue(expect.stringContaining('MergeA'));
    await expect(textarea).toHaveValue(expect.stringContaining('MergeB'));

    await (await dialog.$('button[aria-label="Close"]')).click();
    await dialog.waitForDisplayed({ reverse: true, timeout: UI_TIMEOUT });
  });
});
