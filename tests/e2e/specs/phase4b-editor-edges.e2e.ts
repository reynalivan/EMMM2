import { $, browser, expect } from '@wdio/globals';
import fs from 'fs/promises';
import path from 'path';
import {
  createMockGame,
  addMockMod,
  scheduleMockGameRemoval,
  type MockGame,
} from '../support/fixtures.js';
import { gotoWorkspaceView, seedGameAndOpenDashboard } from '../support/app.js';
import { invokeInApp } from '../support/ipc.js';
import { createObject, reconcile } from '../support/data.js';

interface ModInfo {
  tags?: string[] | null;
  [key: string]: unknown;
}

/**
 * Phase 4b — Editor edges (tc-17 tags, tc-18 multi/malformed INI). Tag
 * add/remove round-trip and multi-INI listing/selection.
 */
describe('Phase 4b — Editor Edges', () => {
  let game: MockGame;
  let gameId: string;
  let modDir: string;

  before(async function () {
    this.timeout(120_000);
    game = await createMockGame('Phase4b');
    gameId = await seedGameAndOpenDashboard(game);
    await createObject(gameId, 'EditObj');
    modDir = await addMockMod(game, 'EditObj', 'EditMod');
    // Second INI file so multi-file listing has something to find.
    await fs.writeFile(path.join(modDir, 'extra.ini'), '[Constants]\n');
    await reconcile(gameId);
  });

  after(() => {
    if (game) scheduleMockGameRemoval(game);
  });

  it('TC-17-02: Tags add then remove round-trips via metadata update', async () => {
    await invokeInApp('update_mod_info', {
      gameId,
      folderPath: modDir,
      update: { tags_add: ['favorite', 'wip'] },
    });
    let info = await invokeInApp<ModInfo>('read_mod_info', { gameId, folderPath: modDir });
    expect(info.tags).toContain('favorite');
    expect(info.tags).toContain('wip');

    await invokeInApp('update_mod_info', {
      gameId,
      folderPath: modDir,
      update: { tags_remove: ['wip'] },
    });
    info = await invokeInApp<ModInfo>('read_mod_info', { gameId, folderPath: modDir });
    expect(info.tags).toContain('favorite');
    expect(info.tags).not.toContain('wip');
  });

  it('TC-18-02: Multiple INI files are listed and each is readable', async () => {
    const entries = await invokeInApp<{ filename: string; document: unknown }[]>(
      'read_mod_ini_documents',
      {
        gameId,
        folderPath: modDir,
      },
    );
    const names = entries.map((entry) => entry.filename);
    expect(names).toContain('mod.ini');
    expect(names).toContain('extra.ini');

    for (const entry of entries) {
      expect(entry.document).toBeDefined();
    }
  });

  it('TC-18-03: ModHealth Assets tab shows semantic role and AdvancedKeybindModal captures & saves keybind', async () => {
    await fs.writeFile(path.join(modDir, 'BodyNormal.dds'), 'DDS ');
    await fs.writeFile(
      path.join(modDir, 'mod.ini'),
      '[TextureOverrideBody]\nhash = 1234abcd\nps-t0 = ResourceBodyNormal\n\n[ResourceBodyNormal]\nfilename = BodyNormal.dds\n\n[KeySwap]\nkey = x\ntype = cycle\n$swap = 0,1\n',
    );
    await reconcile(gameId);

    await gotoWorkspaceView('mods');
    const objItem = await $('[role="button"]*=EditObj');
    await objItem.waitForClickable({ timeout: 10000 });
    await objItem.click();

    const modCard = await $('[role="gridcell"]*=EditMod');
    await modCard.waitForClickable({ timeout: 10000 });
    await modCard.click();

    const diagnosticsTab = await $('[role="tab"]*=Health & Tweaks');
    await diagnosticsTab.waitForClickable({ timeout: 10000 });
    await diagnosticsTab.click();

    const detailsBtn = await $('button=Details');
    await browser.waitUntil(() => detailsBtn.isEnabled(), {
      timeout: 15000,
      timeoutMsg: 'Mod Health Details button stayed disabled',
    });
    await detailsBtn.click();

    const assetsTab = await $('button*=Assets');
    await assetsTab.waitForClickable({ timeout: 5000 });
    await assetsTab.click();

    const normalMapBadge = await $('span[title="NormalMap"]');
    await normalMapBadge.waitForDisplayed({ timeout: 5000 });
    expect(await normalMapBadge.getText()).toContain('Normal Map');

    const closeModalBtn = await $('//dialog[@open]//button[normalize-space(.)="Close"]');
    await closeModalBtn.click();

    const overviewTab = await $('[role="tab"]*=Overview');
    await overviewTab.waitForClickable({ timeout: 5000 });
    await overviewTab.click();

    const editBtn = await $('button[title="Edit keybinds"]');
    await editBtn.waitForClickable({ timeout: 5000 });
    await editBtn.click();

    const captureBtn = await $('button[title="Auto Detect Key Combination"]');
    await captureBtn.waitForClickable({ timeout: 5000 });
    await captureBtn.click();

    const captureZone = await $('//dialog[@open]//div[@tabindex="0"]');
    await captureZone.waitForClickable({ timeout: 5000 });
    await captureZone.click();
    await browser.keys('[');

    const capturedKbd = await $('//dialog[@open]//kbd[normalize-space(.)="["]');
    await capturedKbd.waitForDisplayed({ timeout: 5000 });

    const applyBtn = await $('//dialog[@open]//button[normalize-space(.)="Apply"]');
    await browser.waitUntil(() => applyBtn.isEnabled(), {
      timeout: 5000,
      timeoutMsg: 'AdvancedKeybindModal Apply button stayed disabled after key capture',
    });
    await applyBtn.click();
    await captureZone.waitForExist({ reverse: true, timeout: 5000 });

    const saveIniBtn = await $('button[title="Save INI changes"]');
    await saveIniBtn.scrollIntoView({ block: 'center' });
    await saveIniBtn.waitForClickable({ timeout: 5000 });
    await saveIniBtn.click();

    await browser.waitUntil(
      async () =>
        /^key\s*=\s*no_ctrl no_alt no_shift \[$/im.test(
          await fs.readFile(path.join(modDir, 'mod.ini'), 'utf8'),
        ),
      {
        timeout: 10000,
        timeoutMsg: 'Updated punctuation keybind did not persist to mod.ini',
      },
    );
  });
});
