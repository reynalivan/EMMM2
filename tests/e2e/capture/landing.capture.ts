import { $, browser, expect } from '@wdio/globals';
import fs from 'node:fs/promises';
import path from 'node:path';
import { randomUUID } from 'node:crypto';
import {
  addMockMod,
  createMockGame,
  scheduleMockGameRemoval,
  type MockGame,
} from '../support/fixtures.js';
import { gotoWorkspaceView, seedGamesAndOpenDashboard } from '../support/app.js';
import { getObjects, reconcile, waitForWorkspaceCoreReady } from '../support/data.js';
import { invokeInApp } from '../support/ipc.js';
import type { AppSettings } from '../../../src/shared/api/tauri/bindings.gen.js';

const ROOT = path.resolve('landing/.screenshots');
const THUMBNAILS = path.resolve('tests/e2e/fixtures/landing-thumbnails');
const DEFAULT_STUDIO_MOD_SOURCES = [
  {
    object: 'Hu Tao',
    folderName: 'Afterlife Riff Hu Tao',
    source: 'E:\\Data\\XXMI Launcher\\GIMI\\Mods\\Hu Tao\\DISABLED Afterlife Riff Hu Tao',
  },
] as const;
const WAIT = 30_000;

async function copyDirReadOnly(source: string, destination: string): Promise<void> {
  await fs.cp(source, destination, {
    recursive: true,
    force: true,
    preserveTimestamps: false,
  });
}

async function fileToDataUri(filePath: string): Promise<string> {
  const raw = await fs.readFile(filePath);
  const ext = path.extname(filePath).toLowerCase();
  const mime =
    ext === '.png' ? 'image/png' : ext === '.jpg' || ext === '.jpeg' ? 'image/jpeg' : 'image/webp';
  return `data:${mime};base64,${raw.toString('base64')}`;
}

async function existsDir(target: string): Promise<boolean> {
  try {
    return (await fs.stat(target)).isDirectory();
  } catch {
    return false;
  }
}
const OBJECTS = [
  'Aster',
  'Boreal',
  'Cinder',
  'Dahlia',
  'Ember',
  'Fable',
  'Gale',
  'Halo',
  'Iris',
  'Juno',
  'Kestrel',
  'Lumen',
  'Mira',
  'Nova',
  'Orion',
  'Piper',
  'Quartz',
  'Riven',
  'Solace',
  'Vesper',
] as const;
const CHARACTER_THUMBNAILS = [
  'cobalt-tech.webp',
  'plum-coat.webp',
  'silver-tailored.webp',
  'copper-street.webp',
  'forest-layered.webp',
  'pink-tailored.webp',
  'auburn-layered.webp',
  'braided-cobalt.webp',
] as const;
const ASTER_THUMBNAILS = {
  'Aster Signature': 'ivory-noir.webp',
  'After Dark': 'aster-after-dark.webp',
  'Auburn Edit': 'aster-weekend-form.webp',
  'Blue Hour': 'aster-blue-hour.webp',
  'Braided Cobalt': 'aster-soft-armor.webp',
  'City Formal': 'aster-city-formal.webp',
  'Classic Line': 'aster-classic-line.webp',
  'Cobalt Tech': 'aster-cobalt-tech.webp',
  'Copper Street': 'aster-copper-street.webp',
  'Evening Edit': 'aster-evening-edit.webp',
  'Forest Layered': 'aster-forest-layered.webp',
  'Gallery Look': 'aster-gallery-look.webp',
  'Ivory Noir': 'aster-silver-tailored.webp',
  'Late Shift': 'aster-winter-cut.webp',
  'Modern Uniform': 'aster-plum-atelier.webp',
  'Pink Studio': 'aster-pink-studio.webp',
  'Plum Atelier': 'aster-plum-atelier.webp',
  'Silver Tailored': 'aster-silver-tailored.webp',
  'Midnight Coat': 'aster-after-dark.webp',
  'Soft Armor': 'aster-soft-armor.webp',
  'Studio Layers': 'aster-weekend-form.webp',
  'Winter Cut': 'aster-winter-cut.webp',
  'Weekend Form': 'aster-weekend-form.webp',
  'Night Walk': 'aster-blue-hour.webp',
  'Second Season': 'aster-forest-layered.webp',
  'Studio Variant': 'aster-soft-armor.webp',
  'Evening Variant': 'aster-pink-studio.webp',
  'Travel Variant': 'aster-copper-street.webp',
  'Winter Variant': 'aster-winter-cut.webp',
} as const;
const FASHIONS = [
  'Ivory Noir',
  'Cobalt Tech',
  'Plum Atelier',
  'Silver Tailored',
  'Copper Street',
  'Forest Layered',
  'Pink Studio',
  'Auburn Edit',
  'Braided Cobalt',
  'Midnight Coat',
  'City Formal',
  'Blue Hour',
  'Soft Armor',
  'After Dark',
  'Studio Layers',
  'Winter Cut',
  'Classic Line',
  'Late Shift',
  'Modern Uniform',
  'Evening Edit',
  'Weekend Form',
  'Gallery Look',
  'Night Walk',
  'Second Season',
] as const;
const SAMPLE_KEYBINDINGS = new Map([
  ['After Dark', 'F6'],
  ['Cobalt Tech', 'F9'],
  ['City Formal', 'F10'],
  ['Gallery Look', 'F11'],
]);
const NESTED_VARIANTS = [
  'Studio Variant',
  'Evening Variant',
  'Travel Variant',
  'Winter Variant',
] as const;

interface CollectionSummary {
  id: string;
  name: string;
}

async function addFashionMod(
  game: MockGame,
  object: string,
  name: string,
  ordinal: number,
  thumbnailFile: string,
): Promise<string> {
  const folder = await addMockMod(game, object, name);
  await fs.writeFile(
    path.join(folder, 'mod.ini'),
    `[TextureOverrideLanding${ordinal}]\nhash = ${ordinal.toString(16).padStart(16, '0')}\n`,
  );
  await fs.copyFile(path.join(THUMBNAILS, thumbnailFile), path.join(folder, 'preview.webp'));
  await fs.writeFile(
    path.join(folder, 'info.json'),
    JSON.stringify({ author: 'EMMM Sample Library', description: 'Original sample fashion mod' }),
  );
  return folder;
}

async function waitForImages(): Promise<void> {
  await browser.waitUntil(
    () =>
      browser.execute(() => {
        const images = Array.from(document.querySelectorAll('img')).filter((image) => {
          const r = image.getBoundingClientRect();
          return r.width > 24 && r.height > 24 && r.top < window.innerHeight && r.bottom > 0;
        });
        return images.every((image) => image.complete);
      }),
    {
      timeout: WAIT,
      interval: 150,
      timeoutMsg: 'Visible screenshot images did not finish loading',
    },
  );
  await browser.executeAsync((done: () => void) => {
    requestAnimationFrame(() => requestAnimationFrame(() => done()));
  });
}

async function waitForGridImages(count: number): Promise<void> {
  await browser.waitUntil(
    () =>
      browser.execute(
        (minimum) =>
          Array.from(document.querySelectorAll('[data-testid="folder-grid"] [role="gridcell"] img'))
            .filter((image): image is HTMLImageElement => image instanceof HTMLImageElement)
            .filter((image) => image.complete && image.naturalWidth > 0).length >= minimum,
        count,
      ),
    { timeout: WAIT, interval: 200, timeoutMsg: `Fewer than ${count} mod thumbnails loaded` },
  );
}

async function capture(name: string): Promise<void> {
  await waitForImages();
  // Remove transient error/reload toasts containing local temp paths before public captures.
  await browser.execute(() => {
    document
      .querySelectorAll('.toast, [data-sonner-toaster], [role="alert"], [role="status"]')
      .forEach((el) => {
        if (el.textContent && /Users[\\/]|EMMM_LandingCapture|d3dx\.ini/i.test(el.textContent)) {
          (el as HTMLElement).style.visibility = 'hidden';
        }
      });
  });
  await fs.mkdir(ROOT, { recursive: true });
  const screenshot = Buffer.from(await browser.takeScreenshot(), 'base64');
  const target = path.join(ROOT, `${name}.png`);
  for (let attempt = 0; attempt < 3; attempt += 1) {
    try {
      await fs.writeFile(target, screenshot);
      return;
    } catch (error) {
      if (attempt === 2) throw error;
      await new Promise((resolve) => setTimeout(resolve, 200));
    }
  }
}

async function replaceLocalUserInVisiblePaths(fixtureRoot: string): Promise<void> {
  const localUser = /[\\/]Users[\\/]([^\\/]+)/i.exec(fixtureRoot)?.[1];
  if (!localUser) throw new Error(`Cannot identify local user in fixture path: ${fixtureRoot}`);
  const replacements = await browser.execute((userName) => {
    const nodes = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    let count = 0;
    while (nodes.nextNode()) {
      const text = nodes.currentNode.nodeValue;
      if (text?.includes(userName)) {
        nodes.currentNode.nodeValue = text.replaceAll(userName, 'Sample');
        count += 1;
      }
    }
    return count;
  }, localUser);
  if (replacements === 0) throw new Error('No local user paths were replaced before capture');
}

async function visibleCount(selector: string): Promise<number> {
  return browser.execute(
    (query) =>
      Array.from(document.querySelectorAll(query)).filter((element) => {
        const rect = element.getBoundingClientRect();
        const style = getComputedStyle(element);
        return (
          rect.width > 0 &&
          rect.height > 0 &&
          rect.top < window.innerHeight &&
          rect.bottom > 0 &&
          style.visibility !== 'hidden'
        );
      }).length,
    selector,
  );
}

describe('Opt-in native landing screenshots', function () {
  this.timeout(180_000);
  let game: MockGame;
  const dashboardGames: MockGame[] = [];
  let gameId = '';
  let inbox = '';
  let firstModPath = '';
  let unsafeModPath = '';
  let featuredModPath = '';
  const switchModPaths: string[] = [];

  before(async function () {
    this.timeout(180_000);
    game = await createMockGame('LandingCapture');
    for (const [label, total] of [
      ['Archive Library', 12],
      ['Test Bench', 7],
    ] as const) {
      const dashboardGame = await createMockGame(`Landing${label.replace(' ', '')}`);
      for (let index = 1; index <= total; index += 1) {
        await addMockMod(dashboardGame, label.replace(' ', ''), `Look ${index}`);
      }
      dashboardGames.push(dashboardGame);
    }
    inbox = path.join(path.dirname(game.fixtureRoot), `EMMM_LandingInbox_${Date.now()}`);
    await fs.mkdir(inbox, { recursive: true });

    let ordinal = 1;
    for (const object of OBJECTS) {
      const thumbnailFile =
        object === 'Aster'
          ? ASTER_THUMBNAILS['Aster Signature']
          : CHARACTER_THUMBNAILS[(ordinal - 2) % CHARACTER_THUMBNAILS.length];
      const folder = await addFashionMod(
        game,
        object,
        `${object} Signature`,
        ordinal,
        thumbnailFile,
      );
      if (object === 'Aster') firstModPath = folder;
      ordinal += 1;
    }
    for (const name of FASHIONS) {
      const folder = await addFashionMod(game, 'Aster', name, ordinal, ASTER_THUMBNAILS[name]);
      if (name === 'Ivory Noir') unsafeModPath = folder;
      if (name === 'Blue Hour' || name === 'Copper Street') switchModPaths.push(folder);
      if (name === 'After Dark') featuredModPath = folder;
      const key = SAMPLE_KEYBINDINGS.get(name);
      if (key) {
        await fs.appendFile(
          path.join(folder, 'mod.ini'),
          `\n[Constants]\nglobal $outfit = 0\n\n[KeyOutfitCycle]\nkey = ${key}\ntype = cycle\n$outfit = 0,1,2\n`,
        );
      }
      ordinal += 1;
    }
    for (const name of NESTED_VARIANTS) {
      await addFashionMod(
        game,
        path.join('Aster', 'Capsule Wardrobe'),
        name,
        ordinal,
        ASTER_THUMBNAILS[name],
      );
      ordinal += 1;
    }
    for (const name of ['Aster - Ivory Edit', 'Boreal - Copper Edit', 'Blue Edit', 'After Dark']) {
      const source = path.join(inbox, name);
      await fs.mkdir(source);
      await fs.writeFile(
        path.join(source, 'mod.ini'),
        `[TextureOverrideInbox${ordinal}]\nhash = ${ordinal.toString(16).padStart(16, '0')}\n`,
      );
      await fs.copyFile(
        path.join(
          THUMBNAILS,
          name.startsWith('Aster') || name === 'After Dark'
            ? ASTER_THUMBNAILS['Ivory Noir']
            : CHARACTER_THUMBNAILS[ordinal % CHARACTER_THUMBNAILS.length],
        ),
        path.join(source, 'preview.webp'),
      );
      ordinal += 1;
    }
    await addMockMod(game, 'Vesper', 'Archive Copy A');
    await addMockMod(game, 'Vesper', 'Archive Copy B');

    const [archiveGame, testBenchGame] = dashboardGames;
    if (!archiveGame || !testBenchGame) throw new Error('Dashboard sample games were not created');
    [gameId] = await seedGamesAndOpenDashboard(
      [
        { game, name: 'Studio Library' },
        { game: archiveGame, name: 'Archive Library' },
        { game: testBenchGame, name: 'Test Bench' },
      ],
      WAIT,
    );
    await reconcile(gameId);
    const settings = await invokeInApp<AppSettings>('get_settings');
    await invokeInApp('save_settings', {
      settings: {
        ...settings,
        games: settings.games.map((entry) =>
          entry.id === gameId
            ? { ...entry, ready_to_move_path: inbox, game_exe: game.exePath }
            : entry,
        ),
      },
    });
    await browser.setWindowSize(1600, 1000);
    console.info(
      'LANDING_VIEWPORT',
      await browser.execute(() => ({
        width: window.innerWidth,
        height: window.innerHeight,
      })),
    );
    await waitForWorkspaceCoreReady(gameId, WAIT);
    await browser.waitUntil(async () => (await getObjects(gameId)).length >= OBJECTS.length, {
      timeout: WAIT,
      interval: 250,
      timeoutMsg: 'Sample Object List did not finish indexing',
    });
  });

  after(() => {
    if (game) scheduleMockGameRemoval(game);
    for (const dashboardGame of dashboardGames) scheduleMockGameRemoval(dashboardGame);
    if (inbox) void fs.rm(inbox, { recursive: true, force: true }).catch(() => undefined);
  });

  it('captures a dense workspace, nested folder, and Paste Thumbnail control', async () => {
    await gotoWorkspaceView('mods');
    const aster = (await getObjects(gameId)).find((object) => object.name === 'Aster');
    if (!aster) throw new Error('Aster was not indexed');
    const row = await $(`[data-object-id="${aster.id}"]`);
    await row.waitForClickable({ timeout: WAIT });
    await row.click();
    await $('[data-testid="folder-grid"]').waitForDisplayed({ timeout: WAIT });
    const viewSwitcher = await $('[data-testid="folder-view-switcher"]');
    if (await viewSwitcher.isExisting()) {
      await viewSwitcher.click();
      const gridOption = await $('[data-testid="view-grid"]');
      await gridOption.waitForClickable({ timeout: WAIT });
      await gridOption.click();
    }
    await browser.waitUntil(
      async () => (await visibleCount('[data-testid="folder-grid"] [role="gridcell"]')) >= 9,
      { timeout: WAIT, interval: 150, timeoutMsg: 'Fewer than nine mod cards are visible' },
    );
    const visibleObjects = await visibleCount('[data-object-id]');
    console.info('LANDING_WORKSPACE_VISIBLE_OBJECTS', visibleObjects);
    expect(visibleObjects).toBeGreaterThanOrEqual(8);
    const previewCard = await $(
      '//*[@data-testid="folder-grid"]//*[@role="gridcell"][.//h3[@title="After Dark"]]',
    );
    await previewCard.click();
    await $('button[aria-label="Preview image actions"]').waitForDisplayed({ timeout: WAIT });
    await capture('workspace-library');

    const pack = await $(
      '//*[@data-testid="folder-grid"]//*[@role="gridcell"][.//h3[@title="Capsule Wardrobe"]]',
    );
    await pack.waitForDisplayed({ timeout: WAIT });
    await pack.doubleClick();
    await $(
      '//*[@data-testid="folder-grid"]//*[@role="gridcell"][.//h3[@title="Studio Variant"]]',
    ).waitForDisplayed({ timeout: WAIT });
    await waitForGridImages(4);
    await capture('nested-subfolders');

    await row.click();
    const card = await $(
      '//*[@data-testid="folder-grid"]//*[@role="gridcell"][.//h3[@title="After Dark"]]',
    );
    await card.waitForDisplayed({ timeout: WAIT });
    await card.click();
    await $('button[aria-label="Preview image actions"]').click();
    await $(
      '//*[@role="menuitem" and normalize-space(.)="Paste image from clipboard"]',
    ).waitForDisplayed({
      timeout: WAIT,
    });
    await capture('paste-thumbnail');
    await browser.keys('Escape');

    const healthDetails = await $('//button[normalize-space(.)="Details"]');
    if (await healthDetails.isExisting()) {
      await healthDetails.scrollIntoView();
      await healthDetails.waitForClickable({ timeout: WAIT });
      await healthDetails.click();
      const healthDialog = await $('//dialog[.//h4[normalize-space(.)="Details"]]');
      if (await healthDialog.isExisting()) {
        await healthDialog.waitForDisplayed({ timeout: WAIT });
        await healthDialog.$('button[role="tab"]*=Controls').click();
        await capture('mod-health-details');
        await healthDialog.$('.//button[normalize-space(.)="Close"]').click();
        await healthDialog.waitForDisplayed({ reverse: true, timeout: WAIT });
      }
    }

    await invokeInApp('bulk_toggle_mods', {
      gameId,
      paths: switchModPaths,
      enable: false,
      operationId: `landing-switch-off-${randomUUID()}`,
      intentRevision: null,
      expectedIdentities: null,
    });
    await reconcile(gameId);
    await browser.refresh();
    await waitForWorkspaceCoreReady(gameId, WAIT);
    await gotoWorkspaceView('mods');
    await $(`[data-object-id="${aster.id}"]`).click();
    await $('[data-testid="folder-grid"]').waitForDisplayed({ timeout: WAIT });
    await capture('switch-controls');
    for (const name of ['Blue Hour', 'Copper Street']) {
      const card = await $(
        `//*[@data-testid="folder-grid"]//*[@role="gridcell"][.//h3[@title="${name}"]]`,
      );
      await card.$('input[type="checkbox"]').click();
    }
    await browser.waitUntil(
      async () =>
        (await visibleCount('[data-testid="folder-grid"] input[type="checkbox"]:checked')) >= 2,
      { timeout: WAIT, timeoutMsg: 'Bulk mod selection did not become visible' },
    );
    await capture('switch-bulk-actions');
    const selectedCard = await $(
      '//*[@data-testid="folder-grid"]//*[@role="gridcell"][.//h3[@title="Blue Hour"]]',
    );
    await selectedCard.click({ button: 'right' });
    await $('//*[normalize-space(.)="Pin Selected"]').waitForDisplayed({ timeout: WAIT });
    await capture('pin-mod-menu');
    await browser.keys('Escape');
    for (const name of ['Blue Hour', 'Copper Street']) {
      const card = await $(
        `//*[@data-testid="folder-grid"]//*[@role="gridcell"][.//h3[@title="${name}"]]`,
      );
      await card.$('input[type="checkbox"]').click();
    }
    await invokeInApp('bulk_toggle_mods', {
      gameId,
      paths: switchModPaths,
      enable: true,
      operationId: `landing-switch-on-${randomUUID()}`,
      intentRevision: null,
      expectedIdentities: null,
    });

    await invokeInApp('pin_object', { id: aster.id, pin: true });
    await invokeInApp('bulk_toggle_favorite', {
      gameId,
      folderPaths: [featuredModPath],
      favorite: true,
    });
    await reconcile(gameId);
    await browser.refresh();
    await waitForWorkspaceCoreReady(gameId, WAIT);
    await gotoWorkspaceView('mods');
    await $(`[data-object-id="${aster.id}"]`).click();
    await $('[data-testid="folder-grid"]').waitForDisplayed({ timeout: WAIT });
    await $(
      '//*[@data-testid="folder-grid"]//*[@role="gridcell"][.//h3[@title="After Dark"]]',
    ).click();
    await capture('favorites-filters');
    const objectSearch = await $('[data-testid="object-list-search"] input[type="search"]');
    await objectSearch.click();
    await objectSearch.setValue('Ast');
    await browser.waitUntil(async () => (await visibleCount('[data-object-id]')) === 1, {
      timeout: WAIT,
      timeoutMsg: 'Object search did not filter to Aster',
    });
    await capture('search-filters');
    await objectSearch.setValue('');
  });

  it('captures saved Collections, Safe Mode, and a real switch preview', async () => {
    await invokeInApp('toggle_mod_safe', {
      gameId,
      folderPath: unsafeModPath,
      safe: false,
    });
    await invokeInApp<CollectionSummary>('create_collection', {
      gameId,
      name: 'Blue Hour Set',
      saveMode: 'save_current_state',
    });
    await invokeInApp('bulk_toggle_mods', {
      gameId,
      paths: [firstModPath, unsafeModPath],
      enable: false,
      operationId: `landing-collection-${randomUUID()}`,
      intentRevision: null,
      expectedIdentities: null,
    });
    await reconcile(gameId);
    await invokeInApp<CollectionSummary>('create_collection', {
      gameId,
      name: 'After Dark Set',
      saveMode: 'save_current_state',
    });
    await browser.refresh();
    await waitForWorkspaceCoreReady(gameId, WAIT);
    await browser.execute(() => {
      document.querySelector<HTMLButtonElement>('button[title="App Menu"]')?.click();
    });
    await browser.pause(350);
    await browser.execute(() => {
      document.querySelector<HTMLButtonElement>('[data-testid="nav-collections"]')?.click();
    });
    await $('[data-testid="dashboard-layout"][data-workspace-view="collections"]').waitForExist({
      timeout: WAIT,
    });
    await browser.pause(800);
    await $('//tr[.//span[normalize-space(.)="Blue Hour Set"]]').waitForDisplayed({
      timeout: WAIT,
    });
    await $('//tr[.//span[normalize-space(.)="After Dark Set"]]').waitForDisplayed({
      timeout: WAIT,
    });
    await capture('collections-safe-mode');

    const settings = await invokeInApp<AppSettings>('get_settings');
    await invokeInApp('save_settings', {
      settings: {
        ...settings,
        safety: {
          ...settings.safety,
          runtime_safe_mode_by_game: {
            ...settings.safety.runtime_safe_mode_by_game,
            [gameId]: true,
          },
        },
      },
    });

    const apply = await $(
      '//tr[.//span[normalize-space(.)="Blue Hour Set"]]//button[normalize-space(.)="Apply"]',
    );
    await apply.waitForClickable({ timeout: WAIT });
    await apply.click();
    await $('dialog.modal-open').waitForDisplayed({ timeout: WAIT });
    await browser.waitUntil(
      () => browser.execute(() => !document.querySelector('dialog.modal-open [aria-busy="true"]')),
      { timeout: WAIT, interval: 150, timeoutMsg: 'Collection preview did not settle' },
    );
    await capture('collection-switch-preview');
    await $('//dialog[contains(@class,"modal-open")]//button[normalize-space(.)="Cancel"]').click();
    await $('dialog.modal-open').waitForDisplayed({ reverse: true, timeout: WAIT });
  });

  it('captures the Inbox queue and Smart Classification review', async () => {
    await browser.execute(() => {
      document.querySelector<HTMLButtonElement>('button[title="App Menu"]')?.click();
    });
    await browser.pause(350);
    await browser.execute(() => {
      document.querySelector<HTMLButtonElement>('[data-testid="nav-mod-inbox"]')?.click();
    });
    await $('[data-testid="dashboard-layout"][data-workspace-view="mod-inbox"]').waitForExist({
      timeout: WAIT,
    });
    await browser.pause(1200);
    const inboxRefresh = await $('button[aria-label="Refresh"]');
    if (await inboxRefresh.isExisting()) {
      await inboxRefresh.click();
      await browser.pause(800);
    }
    await $('input[aria-label="Select Aster - Ivory Edit"]').waitForDisplayed({ timeout: WAIT });
    await $('input[aria-label="Select After Dark"]').waitForDisplayed({ timeout: WAIT });
    await replaceLocalUserInVisiblePaths(inbox).catch(() => undefined);
    await replaceLocalUserInVisiblePaths(game.fixtureRoot).catch(() => undefined);
    await capture('mod-inbox');

    const review = await $('button*=Review selected');
    await review.waitForClickable({ timeout: WAIT });
    await review.click();
    await $('dialog[aria-labelledby="match-wizard-title"]').waitForDisplayed({ timeout: WAIT });
    await browser.waitUntil(
      () =>
        browser.execute(() => {
          const dialog = document.querySelector('dialog[aria-labelledby="match-wizard-title"]');
          return Boolean(dialog && !dialog.textContent?.includes('Inspecting sources'));
        }),
      { timeout: WAIT, interval: 150, timeoutMsg: 'Import review did not finish analysis' },
    );
    await replaceLocalUserInVisiblePaths(inbox).catch(() => undefined);
    await replaceLocalUserInVisiblePaths(game.fixtureRoot).catch(() => undefined);
    await capture('smart-classification');
    const reviewDialog = await $('dialog[aria-labelledby="match-wizard-title"]');
    await reviewDialog.$('button[aria-label="Close"]').click();
    await reviewDialog.waitForDisplayed({ reverse: true, timeout: WAIT });
  });

  it('captures Play, Storage Optimizer, and game setup', async () => {
    const openWizard = await $('dialog[aria-labelledby="match-wizard-title"]');
    if (await openWizard.isExisting()) {
      await openWizard.$('button[aria-label="Close"]').click();
      await openWizard.waitForDisplayed({ reverse: true, timeout: WAIT });
    }
    await gotoWorkspaceView('dashboard');
    await $('[data-testid="dashboard-layout"]').waitForDisplayed({ timeout: WAIT });
    await browser.pause(1500);
    await capture('dashboard-play');
    const keyMappingCard = await $('//h2[contains(normalize-space(.), "Key Mapping")]/..');
    if (await keyMappingCard.isExisting()) {
      await keyMappingCard.waitForDisplayed({ timeout: WAIT });
      await browser
        .waitUntil(async () => (await keyMappingCard.getText()).includes('Gallery Look'), {
          timeout: 10_000,
          interval: 200,
          timeoutMsg: 'Sample key mappings did not load on Home',
        })
        .catch(() => undefined);
      await keyMappingCard.scrollIntoView({ block: 'center' });
      await capture('home-key-mapping');
    }

    await gotoWorkspaceView('storage-optimizer');
    const startScan = await $('//button[normalize-space(.)="Start Scan"]');
    await startScan.waitForClickable({ timeout: WAIT });
    await startScan.click();
    await $('table[aria-label="Duplicate Scan Results"]').waitForDisplayed({ timeout: WAIT });
    await $('//button[@role="tab" and normalize-space(.)="High"]').click();
    await replaceLocalUserInVisiblePaths(game.fixtureRoot);
    await capture('storage-optimizer');

    await gotoWorkspaceView('settings');
    await $('[data-testid="settings-tab-catalog"]').click();
    await $('#catalog-assets-heading').waitForDisplayed({ timeout: WAIT });
    await capture('settings-catalog');
    await $('[data-testid="settings-tab-hotkeys"]').click();
    await $('#hotkeys-settings-heading').waitForDisplayed({ timeout: WAIT });
    await capture('settings-hotkeys');

    await $('[data-testid="settings-tab-games"]').click();
    await $('[data-testid="games-add"]').waitForDisplayed({ timeout: WAIT });
    await $('button[title="Edit Game"]').click();
    await $('dialog[open]').waitForDisplayed({ timeout: WAIT });
    await browser.execute(() => {
      const previewPaths = [
        'D:\\Mod Library\\Studio Library\\Mods',
        'D:\\Mod Library\\Inbox',
        'D:\\Games\\Game.exe',
      ];
      let pathIndex = 0;
      for (const input of document.querySelectorAll<HTMLInputElement>(
        'dialog[open] input[type="text"]',
      )) {
        if (/\\Users\\[^\\]+\\/i.test(input.value)) {
          input.value = previewPaths[pathIndex] ?? 'D:\\Mod Library';
          pathIndex += 1;
        }
      }
    });
    await capture('setup-games');
    await browser.keys('Escape');
    await browser.pause(400);
  });

  const ensureStudioSampleMods = async () => {
    for (const sample3d of DEFAULT_STUDIO_MOD_SOURCES) {
      if (await existsDir(sample3d.source)) {
        const dest = path.join(game.modsPath, sample3d.object, sample3d.folderName);
        if (!(await existsDir(dest))) {
          await fs.mkdir(path.dirname(dest), { recursive: true });
          await copyDirReadOnly(sample3d.source, dest);
        }
      }
    }
    await reconcile(gameId);
  };

  it('captures Mods Studio and 3D Lighting Studio from isolated SFW copies', async () => {
    await ensureStudioSampleMods();
    this.timeout(180_000);
    await reconcile(gameId);
    await browser.waitUntil(async () => (await getObjects(gameId)).length >= OBJECTS.length, {
      timeout: WAIT,
      interval: 250,
      timeoutMsg: 'Sample Object List not ready for Studio capture',
    });
    const objects = await getObjects(gameId);
    const aether = objects.find((object) => object.name === 'Aether');
    const huTao = objects.find((object) => object.name === 'Hu Tao');
    if (!aether && !huTao) {
      console.info('Skipping 3D/Studio capture: no SFW mod copies found');
      return;
    }

    await gotoWorkspaceView('mods');
    const primaryObj = huTao ?? aether!;
    const primaryCardTitle = huTao ? 'Afterlife Riff Hu Tao' : 'Aether Redesign';
    const objRow = await $(`[data-object-id="${primaryObj.id}"]`);
    await objRow.waitForClickable({ timeout: WAIT });
    await objRow.click();
    await $('[data-testid="folder-grid"]').waitForDisplayed({ timeout: WAIT });
    const modCard = await $(
      `//*[@data-testid="folder-grid"]//*[@role="gridcell"][.//h3[@title="${primaryCardTitle}"]]`,
    );
    await modCard.waitForDisplayed({ timeout: WAIT });
    await modCard.click();

    const studioBtn = await $('button[title="Mods Studio"]');
    await studioBtn.waitForClickable({ timeout: WAIT });
    await studioBtn.click();
    const studioDialog = await $('dialog[aria-label="Mods Studio"]');
    await studioDialog.waitForDisplayed({ timeout: WAIT });
    await browser.pause(5500);
    await capture('mods-studio-hero');

    const recolorAccordion = await $(
      '//dialog[@aria-label="Mods Studio"]//button[contains(., "Recolor")]',
    );
    if (await recolorAccordion.isExisting()) {
      await recolorAccordion.click();
      await browser.pause(1500);
      await capture('mods-studio-recolor');
    }

    const partsAccordion = await $(
      '//dialog[@aria-label="Mods Studio"]//button[contains(., "Layers & Keys")]',
    );
    if (await partsAccordion.isExisting()) {
      await partsAccordion.click();
      await browser.pause(1200);
      await capture('mods-studio-parts');
    }

    const healthAccordion = await $(
      '//dialog[@aria-label="Mods Studio"]//button[contains(., "Health")]',
    );
    if (await healthAccordion.isExisting()) {
      await healthAccordion.click();
      await browser.pause(1500);
      await capture('mods-studio-doctor');
    }

    const closeStudio = await $(
      '//dialog[@aria-label="Mods Studio"]//button[normalize-space(.)="Close"]',
    );
    if (await closeStudio.isExisting()) {
      await closeStudio.click();
      await browser.pause(600);
    }
    const discardBtn = await $('//button[normalize-space(.)="Discard"]');
    if ((await discardBtn.isExisting()) && (await discardBtn.isDisplayed())) {
      await discardBtn.click();
      await browser.pause(400);
    }
    await browser.execute(() => {
      document.querySelectorAll('dialog[aria-label="Mods Studio"]').forEach((d) => {
        (d as HTMLDialogElement).close?.();
        d.removeAttribute('open');
      });
    });

    if (aether) {
      const aetherRow = await $(`[data-object-id="${aether.id}"]`);
      await aetherRow.waitForClickable({ timeout: WAIT });
      await aetherRow.click();
      await $('[data-testid="folder-grid"]').waitForDisplayed({ timeout: WAIT });
      const aetherCard = await $(
        '//*[@data-testid="folder-grid"]//*[@role="gridcell"][.//h3[@title="Aether Redesign"]]',
      );
      await aetherCard.waitForDisplayed({ timeout: WAIT });
      await aetherCard.click();

      // Also capture Aether in Mods Studio so we can pick the sharpest 3D face/model.
      const aetherStudioBtn = await $('button[title="Mods Studio"]');
      if (await aetherStudioBtn.isExisting()) {
        await aetherStudioBtn.click();
        const aetherStudioDialog = await $('dialog[aria-label="Mods Studio"]');
        await aetherStudioDialog.waitForDisplayed({ timeout: WAIT });
        await browser.pause(5500);
        await capture('mods-studio-aether');
        await browser.execute(() => {
          document.querySelectorAll('dialog[aria-label="Mods Studio"]').forEach((d) => {
            (d as HTMLDialogElement).close?.();
            d.removeAttribute('open');
          });
        });
        await browser.pause(400);
      }
    }

    const open3dBtn = await $('button[aria-label="3D Studio"]');
    await open3dBtn.waitForClickable({ timeout: WAIT });
    await open3dBtn.click();
    const lightingDialog = await $('dialog[aria-label="3D Lighting Studio"]');
    await lightingDialog.waitForDisplayed({ timeout: WAIT });
    await browser.pause(5500);
    await capture('viewer-3d-lighting');

    const togglesTab = await $(
      '//dialog[@aria-label="3D Lighting Studio"]//button[contains(., "Toggles")]',
    );
    if (await togglesTab.isExisting()) {
      await togglesTab.click();
      await browser.pause(1200);
      await capture('viewer-3d-toggles');
    }

    await browser.execute(() => {
      document.querySelectorAll('dialog[open]').forEach((d) => {
        (d as HTMLDialogElement).close?.();
        d.removeAttribute('open');
      });
    });
  });

  it('captures Discover, Diagnostics, History, Browser, and onboarding', async () => {
    this.timeout(120_000);
    const sampleThumbFiles = [
      'aster-after-dark.webp',
      'aster-cobalt-tech.webp',
      'aster-city-formal.webp',
      'aster-evening-edit.webp',
      'aster-gallery-look.webp',
      'aster-plum-atelier.webp',
      'aster-silver-tailored.webp',
      'aster-winter-cut.webp',
    ];
    const thumbUris = await Promise.all(
      sampleThumbFiles.map((file) => fileToDataUri(path.join(THUMBNAILS, file))),
    );
    const sampleCards = [
      { name: 'After Dark Atelier', author: 'AtelierN' },
      { name: 'Cobalt Tech Streetwear', author: 'StudioWorks' },
      { name: 'City Formal Capsule', author: 'KiteLabs' },
      { name: 'Evening Edit Set', author: 'Northline' },
      { name: 'Gallery Look + Toggles', author: 'AtelierN' },
      { name: 'Plum Atelier Edition', author: 'VelaMod' },
      { name: 'Silver Tailored Coat', author: 'StudioWorks' },
      { name: 'Winter Cut Layers', author: 'KiteLabs' },
      { name: 'Soft Armor Variant', author: 'Northline' },
      { name: 'Copper Street Knit', author: 'VelaMod' },
      { name: 'Forest Layered Outfit', author: 'AtelierN' },
      { name: 'Ivory Noir Formal', author: 'StudioWorks' },
    ];

    // Also capture Discover safely with zero leftover dialogs.
    await browser.execute(() => {
      document.querySelectorAll('dialog[open]').forEach((d) => {
        (d as HTMLDialogElement).close?.();
        d.removeAttribute('open');
      });
    });
    await gotoWorkspaceView('discover');
    await browser.pause(2500);
    await browser.execute(
      (thumbs, cards) => {
        const cardEls = Array.from(document.querySelectorAll('article'));
        cardEls.forEach((card, idx) => {
          const sample = cards[idx % cards.length];
          const thumb = thumbs[idx % thumbs.length];
          // Force-replace card artwork container to remove any NSFW placeholder/eye-off overlay.
          const mediaBox = card.querySelector('div[class*="aspect-"], button[class*="aspect-"]');
          if (mediaBox) {
            const badges = Array.from(mediaBox.querySelectorAll('span')).filter((s) =>
              /^(Skins|UI|Weapons|Tools|Objects|Other|Gadget|Waverider)$/i.test(
                s.textContent?.trim() ?? '',
              ),
            );
            const badgeClone = badges[0]?.cloneNode(true) ?? null;
            mediaBox.innerHTML = '';
            const img = document.createElement('img');
            img.src = thumb;
            img.alt = sample.name;
            img.className = 'h-full w-full object-cover object-top';
            mediaBox.appendChild(img);
            if (badgeClone) mediaBox.appendChild(badgeClone);
          } else {
            const img = card.querySelector('img');
            if (img) {
              img.src = thumb;
              img.style.filter = 'none';
              img.style.opacity = '1';
            }
          }
          const title = card.querySelector('h3, h4');
          if (title) title.textContent = sample.name;
          // Anonymize author row text directly (avoid touching likes/views/install counts).
          const authorBtn = card.querySelector(
            'button[title*="author" i], button[class*="truncate"], a[class*="truncate"], div[class*="truncate"] button',
          );
          if (authorBtn) {
            authorBtn.textContent = sample.author;
          } else {
            card.querySelectorAll('span, button').forEach((el) => {
              if (el.children.length === 0) {
                const txt = el.textContent?.trim() ?? '';
                if (
                  txt.length >= 4 &&
                  txt.length <= 22 &&
                  !/^Install$|^Skins$|^UI$|^Weapons$|^Tools$|^Objects$|^Other$|^\d|^v\d|^[0-9.]+[kmhwd]$|^After Dark|^Cobalt Tech|^City Formal|^Evening Edit|^Gallery Look|^Plum Atelier|^Silver Tailored|^Winter Cut|^Soft Armor|^Copper Street|^Forest Layered|^Ivory Noir/i.test(
                    txt,
                  )
                ) {
                  el.textContent = sample.author;
                }
              }
            });
          }
        });
      },
      thumbUris,
      sampleCards,
    );
    await browser.pause(500);
    await capture('discover-gamebanana');

    await gotoWorkspaceView('diagnostics');
    await browser.pause(800);
    const diagStart = await $('//button[contains(normalize-space(.), "Start Scan")]');
    if (await diagStart.isExisting()) {
      await diagStart.waitForClickable({ timeout: WAIT });
      await diagStart.click();
      await browser
        .waitUntil(
          () =>
            browser.execute(() => !document.body.textContent?.includes('Run a full health check')),
          { timeout: 15_000, interval: 250, timeoutMsg: 'Diagnostics scan did not transition' },
        )
        .catch(() => undefined);
      await browser.pause(2000);
    }
    await capture('diagnostics');

    await gotoWorkspaceView('browser');
    await browser.pause(1500);
    await capture('browser-downloads');

    const historyBtn = await $('[data-testid="topbar-history-btn"]');
    if (await historyBtn.isExisting()) {
      await historyBtn.click();
      await browser.pause(600);
      const seeAll = await $('[data-testid="history-popover-see-all"]');
      if (await seeAll.isExisting()) {
        await seeAll.waitForClickable({ timeout: WAIT });
        await seeAll.click();
        await browser.pause(1200);
        await capture('history-checkpoints');
      } else {
        await capture('history-checkpoints');
      }
    }
  });

  it('captures final Studio, 3D Lighting, Discover, Diagnostics, Browser, and History', async () => {
    this.timeout(180_000);
    await ensureStudioSampleMods();
    await reconcile(gameId);
    const navTo = async (view: string) => {
      await browser.execute(() => {
        const menu = document.querySelector<HTMLButtonElement>('button[title="App Menu"]');
        menu?.click();
      });
      await browser.pause(350);
      await browser.execute((v) => {
        const item = document.querySelector<HTMLButtonElement>(`[data-testid="nav-${v}"]`);
        item?.click();
      }, view);
      await $(`[data-testid="dashboard-layout"][data-workspace-view="${view}"]`).waitForExist({
        timeout: WAIT,
      });
      await browser.pause(600);
    };

    const objects = await getObjects(gameId);
    const aether = objects.find((object) => object.name === 'Aether');
    const huTao = objects.find((object) => object.name === 'Hu Tao');

    if (huTao) {
      await navTo('mods');
      await $(`[data-object-id="${huTao.id}"]`).click();
      await $('[data-testid="folder-grid"]').waitForDisplayed({ timeout: WAIT });
      await $(
        '//*[@data-testid="folder-grid"]//*[@role="gridcell"][.//h3[@title="Afterlife Riff Hu Tao"]]',
      ).click();
      await browser.pause(400);
      const studioBtn = await $('button[title="Mods Studio"]');
      if (await studioBtn.isExisting()) {
        await browser.execute(() => {
          document.querySelector<HTMLButtonElement>('button[title="Mods Studio"]')?.click();
        });
        await $('dialog[aria-label="Mods Studio"]').waitForDisplayed({ timeout: WAIT });
        await browser.pause(4000);
        const getFace = await $(
          '//dialog[@aria-label="Mods Studio"]//button[contains(., "Get Face")]',
        );
        if (await getFace.isExisting()) {
          await getFace.click();
          await browser.pause(6500);
        }
        await browser.execute(() => {
          const front = Array.from(
            document.querySelectorAll<HTMLButtonElement>('dialog[aria-label="Mods Studio"] button'),
          ).find((b) => b.textContent?.trim() === 'Front');
          front?.click();
          document
            .querySelectorAll('.toast, [data-sonner-toaster], [role="status"]')
            .forEach((el) => {
              (el as HTMLElement).style.display = 'none';
            });
        });
        await browser.pause(800);
        await capture('mods-studio-hero');

        const recolorBtn = await $(
          '//dialog[@aria-label="Mods Studio"]//button[contains(., "Recolor")]',
        );
        if (await recolorBtn.isExisting()) {
          await recolorBtn.click();
          await browser.pause(900);
          await capture('mods-studio-recolor');
        }
        const partsBtn = await $(
          '//dialog[@aria-label="Mods Studio"]//button[contains(., "Layers & Keys")]',
        );
        if (await partsBtn.isExisting()) {
          await partsBtn.click();
          await browser.pause(900);
          await capture('mods-studio-parts');
        }
        const healthBtn = await $(
          '//dialog[@aria-label="Mods Studio"]//button[contains(., "Health")]',
        );
        if (await healthBtn.isExisting()) {
          await healthBtn.click();
          await browser.pause(900);
          await capture('mods-studio-doctor');
        }
        await browser.execute(() => {
          const close = document.querySelector<HTMLButtonElement>(
            'dialog[aria-label="Mods Studio"] button[aria-label="Close"]',
          );
          const back = Array.from(
            document.querySelectorAll<HTMLButtonElement>('dialog[aria-label="Mods Studio"] button'),
          ).find((b) => b.textContent?.trim() === 'Close');
          (close ?? back)?.click();
        });
        await browser.pause(600);
      }

      // Capture Hu Tao (with clean default face already loaded — no double face!) in 3D Lighting Studio.
      await browser.execute(() => {
        document.querySelector<HTMLButtonElement>('button[aria-label="3D Studio"]')?.click();
      });
      await $('dialog[aria-label="3D Lighting Studio"]').waitForDisplayed({ timeout: WAIT });
      await browser.pause(4500);
      const lookTab = await $(
        '//dialog[@aria-label="3D Lighting Studio"]//button[contains(., "Look")]',
      );
      if (await lookTab.isExisting()) {
        await lookTab.click();
        await browser.pause(800);
      }
      await browser.execute(() => {
        const front = Array.from(
          document.querySelectorAll<HTMLButtonElement>(
            'dialog[aria-label="3D Lighting Studio"] button',
          ),
        ).find((b) => b.textContent?.trim() === 'Front');
        front?.click();
        document
          .querySelectorAll('.toast, [data-sonner-toaster], [role="status"]')
          .forEach((el) => {
            (el as HTMLElement).style.display = 'none';
          });
      });
      await browser.pause(800);
      await capture('viewer-3d-lighting');
      const togglesTab = await $(
        '//dialog[@aria-label="3D Lighting Studio"]//button[contains(., "Toggles")]',
      );
      if (await togglesTab.isExisting()) {
        await togglesTab.click();
        await browser.pause(900);
        await capture('viewer-3d-toggles');
      }
      await browser.execute(() => {
        document
          .querySelector<HTMLButtonElement>(
            'dialog[aria-label="3D Lighting Studio"] button[aria-label="Close"]',
          )
          ?.click();
      });
      await browser.pause(600);
    }

    if (process.env.CAPTURE_AETHER_FACE === '1' && aether) {
      await navTo('mods');
      await $(`[data-object-id="${aether.id}"]`).click();
      await $('[data-testid="folder-grid"]').waitForDisplayed({ timeout: WAIT });
      await $(
        '//*[@data-testid="folder-grid"]//*[@role="gridcell"][.//h3[@title="Aether Redesign"]]',
      ).click();
      await browser.pause(400);
      await browser.execute(() => {
        document.querySelector<HTMLButtonElement>('button[aria-label="3D Studio"]')?.click();
      });
      await $('dialog[aria-label="3D Lighting Studio"]').waitForDisplayed({ timeout: WAIT });
      await browser.pause(4500);
      const getFace3d = await $(
        '//dialog[@aria-label="3D Lighting Studio"]//button[contains(., "Get Face")]',
      );
      if (await getFace3d.isExisting()) {
        await getFace3d.click();
        await browser.pause(5500);
      }
      const lookTab = await $(
        '//dialog[@aria-label="3D Lighting Studio"]//button[contains(., "Look")]',
      );
      if (await lookTab.isExisting()) {
        await lookTab.click();
        await browser.pause(800);
      }
      await capture('viewer-3d-lighting');
      const togglesTab = await $(
        '//dialog[@aria-label="3D Lighting Studio"]//button[contains(., "Toggles")]',
      );
      if (await togglesTab.isExisting()) {
        await togglesTab.click();
        await browser.pause(1000);
        await capture('viewer-3d-toggles');
      }
      await browser.execute(() => {
        document
          .querySelector<HTMLButtonElement>(
            'dialog[aria-label="3D Lighting Studio"] button[aria-label="Close"]',
          )
          ?.click();
      });
      await browser.pause(600);
    }

    const sampleThumbFiles = [
      'aster-after-dark.webp',
      'aster-cobalt-tech.webp',
      'aster-city-formal.webp',
      'aster-evening-edit.webp',
      'aster-gallery-look.webp',
      'aster-plum-atelier.webp',
      'aster-silver-tailored.webp',
      'aster-winter-cut.webp',
    ];
    const thumbUris = await Promise.all(
      sampleThumbFiles.map((file) => fileToDataUri(path.join(THUMBNAILS, file))),
    );
    const sampleCards = [
      { name: 'After Dark Atelier', author: 'AtelierN' },
      { name: 'Cobalt Tech Streetwear', author: 'StudioWorks' },
      { name: 'City Formal Capsule', author: 'KiteLabs' },
      { name: 'Evening Edit Set', author: 'Northline' },
      { name: 'Gallery Look + Toggles', author: 'AtelierN' },
      { name: 'Plum Atelier Edition', author: 'VelaMod' },
      { name: 'Silver Tailored Coat', author: 'StudioWorks' },
      { name: 'Winter Cut Layers', author: 'KiteLabs' },
      { name: 'Soft Armor Variant', author: 'Northline' },
      { name: 'Copper Street Knit', author: 'VelaMod' },
      { name: 'Forest Layered Outfit', author: 'AtelierN' },
      { name: 'Ivory Noir Formal', author: 'StudioWorks' },
    ];

    await navTo('discover');
    await browser.pause(2800);
    await browser.execute(
      (thumbs, cards) => {
        document.querySelectorAll('article').forEach((card, idx) => {
          const sample = cards[idx % cards.length];
          const thumb = thumbs[idx % thumbs.length];
          // Non-destructive style overrides only (never mutate React child lists).
          const mediaBox = card.querySelector<HTMLElement>(
            'div[class*="aspect-"], button[class*="aspect-"]',
          );
          if (mediaBox) {
            mediaBox.style.backgroundImage = `url("${thumb}")`;
            mediaBox.style.backgroundSize = 'cover';
            mediaBox.style.backgroundPosition = 'center top';
            mediaBox.querySelectorAll<HTMLImageElement>('img').forEach((img) => {
              img.src = thumb;
              img.style.opacity = '1';
              img.style.filter = 'none';
            });
            // Hide blur/eye-off overlays without removing DOM nodes.
            mediaBox.querySelectorAll<HTMLElement>('button, div').forEach((el) => {
              const txt = el.textContent?.trim() ?? '';
              if (
                txt === 'Click to view' ||
                (el.querySelector('svg') &&
                  !el.querySelector('img') &&
                  el.className.includes('inset-0'))
              ) {
                el.style.visibility = 'hidden';
              }
            });
          }
          const title = card.querySelector('h3, h4');
          if (title) title.textContent = sample.name;
          card.querySelectorAll<HTMLElement>('span, button, a').forEach((el) => {
            if (el.children.length === 0) {
              const txt = el.textContent?.trim() ?? '';
              if (
                txt &&
                txt.length >= 3 &&
                txt.length <= 22 &&
                !/^Install$|^Skins$|^UI$|^Weapons$|^Tools$|^Objects$|^Other$|^Gadget$|^Waverider$|^Cutscenes$|^All$|^v\d|^\d|^After Dark|^Cobalt Tech|^City Formal|^Evening Edit|^Gallery Look|^Plum Atelier|^Silver Tailored|^Winter Cut|^Soft Armor|^Copper Street|^Forest Layered|^Ivory Noir/i.test(
                  txt,
                )
              ) {
                el.textContent = sample.author;
              }
            }
          });
        });
      },
      thumbUris,
      sampleCards,
    );
    await browser.pause(400);
    await capture('discover-gamebanana');

    await navTo('diagnostics');
    await browser.pause(600);
    await browser.execute(() => {
      const btn = Array.from(document.querySelectorAll<HTMLButtonElement>('button')).find((b) =>
        b.textContent?.includes('Start Scan'),
      );
      btn?.click();
    });
    await browser.pause(4500);
    await capture('diagnostics');

    await navTo('browser');
    await browser.pause(1500);
    await capture('browser-downloads');

    await browser.execute(() => {
      document.querySelector<HTMLButtonElement>('[data-testid="topbar-history-btn"]')?.click();
    });
    await browser.pause(500);
    await browser.execute(() => {
      document.querySelector<HTMLButtonElement>('[data-testid="history-popover-see-all"]')?.click();
    });
    await browser.pause(1200);
    await capture('history-checkpoints');
  });

  it('captures Storage Optimizer tabs and KeyViewer settings', async () => {
    this.timeout(120_000);
    await reconcile(gameId);
    const navTo = async (view: string) => {
      await browser.execute(() => {
        document.querySelector<HTMLButtonElement>('button[title="App Menu"]')?.click();
      });
      await browser.pause(350);
      await browser.execute((v) => {
        document.querySelector<HTMLButtonElement>(`[data-testid="nav-${v}"]`)?.click();
      }, view);
      await $(`[data-testid="dashboard-layout"][data-workspace-view="${view}"]`).waitForExist({
        timeout: WAIT,
      });
      await browser.pause(700);
    };

    const clickTabByText = async (label: string) => {
      await browser.execute((lbl) => {
        const btn = Array.from(document.querySelectorAll<HTMLButtonElement>('button')).find(
          (b) => b.textContent?.trim() === lbl,
        );
        btn?.click();
      }, label);
      await browser.pause(1200);
    };

    await navTo('storage-optimizer');
    await browser.execute(() => {
      const btn = Array.from(document.querySelectorAll<HTMLButtonElement>('button')).find((b) =>
        b.textContent?.includes('Start Scan'),
      );
      btn?.click();
    });
    await browser.pause(3000);
    await replaceLocalUserInVisiblePaths(game.fixtureRoot).catch(() => undefined);
    await capture('storage-optimizer');

    await clickTabByText('Optimize');
    await browser.execute(() => {
      const btn = Array.from(document.querySelectorAll<HTMLButtonElement>('button')).find((b) =>
        /Scan Potential|Scan All|Run Check/i.test(b.textContent ?? ''),
      );
      btn?.click();
    });
    await browser.pause(3000);
    await capture('storage-optimizer-optimize');

    await clickTabByText('Archive');
    await browser.pause(1200);
    await capture('storage-optimizer-archive');

    await clickTabByText('Cleanup');
    await browser.execute(() => {
      const btn = Array.from(document.querySelectorAll<HTMLButtonElement>('button')).find((b) =>
        /Scan All|Start Scan|Check All/i.test(b.textContent ?? ''),
      );
      btn?.click();
    });
    await browser.pause(3000);
    await capture('storage-optimizer-cleanup');

    await navTo('settings');
    await browser.execute(() => {
      document.querySelector<HTMLButtonElement>('[data-testid="settings-tab-keyviewer"]')?.click();
    });
    await browser.pause(1500);
    await capture('settings-keyviewer');

    await browser.execute(() => {
      document.querySelector<HTMLButtonElement>('[data-testid="settings-tab-hotkeys"]')?.click();
    });
    await browser.pause(1200);
    await capture('settings-hotkeys');
  });

  it('captures remaining refreshed screenshots', async () => {
    this.timeout(150_000);
    await reconcile(gameId);
    const navTo = async (view: string) => {
      await browser.execute(() => {
        document.querySelector<HTMLButtonElement>('button[title="App Menu"]')?.click();
      });
      await browser.pause(350);
      await browser.execute((v) => {
        document.querySelector<HTMLButtonElement>(`[data-testid="nav-${v}"]`)?.click();
      }, view);
      await $(`[data-testid="dashboard-layout"][data-workspace-view="${view}"]`).waitForExist({
        timeout: WAIT,
      });
      await browser.pause(700);
    };

    // 1 & 2. Collections & Switch Preview
    await invokeInApp('toggle_mod_safe', { gameId, folderPath: unsafeModPath, safe: false });
    await invokeInApp<CollectionSummary>('create_collection', {
      gameId,
      name: 'Blue Hour Set',
      saveMode: 'save_current_state',
    });
    await invokeInApp('bulk_toggle_mods', {
      gameId,
      paths: [firstModPath, unsafeModPath],
      enable: false,
      operationId: `landing-col-refresh-${randomUUID()}`,
      intentRevision: null,
      expectedIdentities: null,
    });
    await reconcile(gameId);
    await invokeInApp<CollectionSummary>('create_collection', {
      gameId,
      name: 'After Dark Set',
      saveMode: 'save_current_state',
    });
    await navTo('collections');
    await browser.pause(1500);
    await capture('collections-safe-mode');

    await browser.execute(() => {
      const row = Array.from(document.querySelectorAll('tr, [role="row"], div')).find((el) =>
        el.textContent?.includes('Blue Hour Set'),
      );
      const applyBtn = row
        ? Array.from(row.querySelectorAll<HTMLButtonElement>('button')).find((b) =>
            /Apply/i.test(b.textContent ?? ''),
          )
        : Array.from(document.querySelectorAll<HTMLButtonElement>('button')).find(
            (b) => b.textContent?.trim() === 'Apply',
          );
      applyBtn?.click();
    });
    await browser.pause(1800);
    await capture('collection-switch-preview');
    await browser.execute(() => {
      const cancel = Array.from(document.querySelectorAll<HTMLButtonElement>('dialog button')).find(
        (b) => /Cancel|Close/i.test(b.textContent ?? ''),
      );
      cancel?.click();
    });
    await browser.pause(500);

    // 3 & 4. Mod Inbox & Smart Classification
    await navTo('mod-inbox');
    await browser.pause(1800);
    await replaceLocalUserInVisiblePaths(game.fixtureRoot).catch(() => undefined);
    await capture('mod-inbox');
    await browser.execute(() => {
      const selectAll = document.querySelector<HTMLInputElement>('input[type="checkbox"]');
      if (selectAll && !selectAll.checked) selectAll.click();
    });
    await browser.pause(500);
    await browser.execute(() => {
      const reviewBtn = Array.from(document.querySelectorAll<HTMLButtonElement>('button')).find(
        (b) => /Review/i.test(b.textContent ?? ''),
      );
      reviewBtn?.click();
    });
    await browser.pause(3500);
    await replaceLocalUserInVisiblePaths(game.fixtureRoot).catch(() => undefined);
    await capture('smart-classification');
    await browser.execute(() => {
      const closeBtn = document.querySelector<HTMLButtonElement>(
        'dialog[aria-labelledby="match-wizard-title"] button[aria-label="Close"]',
      );
      closeBtn?.click();
    });
    await browser.pause(500);

    // 5 & 6. Settings Catalog & Setup Games
    await navTo('settings');
    await browser.execute(() => {
      document.querySelector<HTMLButtonElement>('[data-testid="settings-tab-catalog"]')?.click();
    });
    await browser.pause(1200);
    await capture('settings-catalog');

    await browser.execute(() => {
      document.querySelector<HTMLButtonElement>('[data-testid="settings-tab-games"]')?.click();
    });
    await browser.pause(1000);
    await browser.execute(() => {
      document.querySelector<HTMLButtonElement>('button[title="Edit Game"]')?.click();
    });
    await browser.pause(1000);
    await browser.execute(() => {
      const previewPaths = [
        'D:\\Mod Library\\Studio Library\\Mods',
        'D:\\Mod Library\\Inbox',
        'D:\\Games\\Game.exe',
      ];
      let pathIndex = 0;
      for (const input of document.querySelectorAll<HTMLInputElement>(
        'dialog[open] input[type="text"]',
      )) {
        if (/\\Users\\[^\\]+\\/i.test(input.value)) {
          input.value = previewPaths[pathIndex] ?? 'D:\\Mod Library';
          pathIndex += 1;
        }
      }
    });
    await capture('setup-games');
    await browser.execute(() => {
      const close = Array.from(
        document.querySelectorAll<HTMLButtonElement>('dialog[open] button'),
      ).find((b) => /Cancel|Close/i.test(b.textContent ?? ''));
      close?.click();
    });
    await browser.pause(500);

    // 7. History & Backups (opened from Dashboard where topbar history button is always visible!)
    await navTo('dashboard');
    await browser.pause(1000);
    await browser.execute(() => {
      document.querySelector<HTMLButtonElement>('[data-testid="topbar-history-btn"]')?.click();
    });
    await browser.pause(700);
    await browser.execute(() => {
      document.querySelector<HTMLButtonElement>('[data-testid="history-popover-see-all"]')?.click();
    });
    await browser.pause(1500);
    await capture('history-checkpoints');
  });

  it('captures Mods Studio Skin and 3D Body Shape sliders', async () => {
    this.timeout(90_000);
    await ensureStudioSampleMods();
    const objects = await getObjects(gameId);
    const huTao = objects.find((object) => object.name === 'Hu Tao');
    if (!huTao) throw new Error('Hu Tao sample mod was not found');
    await browser.execute(() => {
      document.querySelector<HTMLButtonElement>('button[title="App Menu"]')?.click();
    });
    await browser.pause(300);
    await browser.execute(() => {
      document.querySelector<HTMLButtonElement>('[data-testid="nav-mods"]')?.click();
    });
    await $(`[data-object-id="${huTao.id}"]`).waitForClickable({ timeout: WAIT });
    await $(`[data-object-id="${huTao.id}"]`).click();
    await $('[data-testid="folder-grid"]').waitForDisplayed({ timeout: WAIT });
    await $(
      '//*[@data-testid="folder-grid"]//*[@role="gridcell"][.//h3[@title="Afterlife Riff Hu Tao"]]',
    ).click();
    await browser.pause(400);
    await browser.execute(() => {
      document.querySelector<HTMLButtonElement>('button[title="Mods Studio"]')?.click();
    });
    await $('dialog[aria-label="Mods Studio"]').waitForDisplayed({ timeout: WAIT });
    await browser.pause(3500);
    const getFace = await $('//dialog[@aria-label="Mods Studio"]//button[contains(., "Get Face")]');
    if (await getFace.isExisting()) {
      await getFace.click();
      await browser.pause(6000);
    }
    await browser.execute(() => {
      const front = Array.from(
        document.querySelectorAll<HTMLButtonElement>('dialog[aria-label="Mods Studio"] button'),
      ).find((b) => b.textContent?.trim() === 'Front');
      front?.click();
      document.querySelectorAll('.toast, [data-sonner-toaster], [role="status"]').forEach((el) => {
        (el as HTMLElement).style.display = 'none';
      });
    });
    await browser.pause(700);

    const clickStudioButton = async (label: string) => {
      await browser.execute((text) => {
        const dialog = document.querySelector('dialog[aria-label="Mods Studio"]');
        if (!dialog) return;
        const btn = Array.from(dialog.querySelectorAll<HTMLButtonElement>('button')).find(
          (b) => b.textContent?.trim() === text || b.textContent?.trim().includes(text),
        );
        btn?.click();
      }, label);
    };

    const skinBtn = await $('//dialog[@aria-label="Mods Studio"]//button[contains(., "Skin")]');
    if (await skinBtn.isExisting()) {
      await skinBtn.click();
      await browser.pause(500);
      await clickStudioButton('Caramel');
      await browser.pause(300);
      await clickStudioButton('Lv 4');
      await browser.pause(2200);
      await capture('mods-studio-skin');
      await clickStudioButton('Reset');
      await browser.pause(1200);
    }

    const shapeBtn = await $(
      '//dialog[@aria-label="Mods Studio"]//button[contains(., "Body Shape")]',
    );
    if (await shapeBtn.isExisting()) {
      await shapeBtn.click();
      await browser.pause(500);
      await clickStudioButton('Curvy');
      await browser.pause(2200);
      await capture('mods-studio-body-shape');
      await clickStudioButton('Original');
      await browser.pause(1000);
    }

    const recolorBtn = await $(
      '//dialog[@aria-label="Mods Studio"]//button[contains(., "Recolor")]',
    );
    if (await recolorBtn.isExisting()) {
      await recolorBtn.click();
      await browser.pause(500);
      const hairToggle = await $(
        'dialog[aria-label="Mods Studio"] input[type="checkbox"][aria-label="Hair"]',
      );
      if (await hairToggle.isExisting()) {
        await hairToggle.click();
        await browser.pause(2400);
      }
      await capture('mods-studio-recolor');
    }
  });

  it('captures Mods Studio Recolor live 3D effect', async () => {
    this.timeout(90_000);
    await ensureStudioSampleMods();
    const objects = await getObjects(gameId);
    const huTao = objects.find((object) => object.name === 'Hu Tao');
    if (!huTao) throw new Error('Hu Tao sample mod was not found');
    await browser.execute(() => {
      document.querySelector<HTMLButtonElement>('button[title="App Menu"]')?.click();
    });
    await browser.pause(300);
    await browser.execute(() => {
      document.querySelector<HTMLButtonElement>('[data-testid="nav-mods"]')?.click();
    });
    await $(`[data-object-id="${huTao.id}"]`).waitForClickable({ timeout: WAIT });
    await $(`[data-object-id="${huTao.id}"]`).click();
    await $('[data-testid="folder-grid"]').waitForDisplayed({ timeout: WAIT });
    await $(
      '//*[@data-testid="folder-grid"]//*[@role="gridcell"][.//h3[@title="Afterlife Riff Hu Tao"]]',
    ).click();
    await browser.pause(400);
    await browser.execute(() => {
      document.querySelector<HTMLButtonElement>('button[title="Mods Studio"]')?.click();
    });
    await $('dialog[aria-label="Mods Studio"]').waitForDisplayed({ timeout: WAIT });
    await browser.pause(3500);
    const getFace = await $('//dialog[@aria-label="Mods Studio"]//button[contains(., "Get Face")]');
    if (await getFace.isExisting()) {
      await getFace.click();
      await browser.pause(6000);
    }
    await browser.execute(() => {
      const front = Array.from(
        document.querySelectorAll<HTMLButtonElement>('dialog[aria-label="Mods Studio"] button'),
      ).find((b) => b.textContent?.trim() === 'Front');
      front?.click();
      document.querySelectorAll('.toast, [data-sonner-toaster], [role="status"]').forEach((el) => {
        (el as HTMLElement).style.display = 'none';
      });
    });
    await browser.pause(600);
    const recolorBtn = await $(
      '//dialog[@aria-label="Mods Studio"]//button[contains(., "Recolor")]',
    );
    await recolorBtn.click();
    await browser.pause(500);
    const hairToggle = await $(
      'dialog[aria-label="Mods Studio"] input[type="checkbox"][aria-label="Hair"]',
    );
    await hairToggle.waitForExist({ timeout: WAIT });
    await hairToggle.click();
    await browser.pause(2500);
    await capture('mods-studio-recolor');
  });

  it('captures Body Shape Before and After Voluptuous compare', async () => {
    this.timeout(90_000);
    await ensureStudioSampleMods();
    const objects = await getObjects(gameId);
    const huTao = objects.find((object) => object.name === 'Hu Tao');
    if (!huTao) throw new Error('Hu Tao sample mod was not found');
    await browser.execute(() => {
      document.querySelector<HTMLButtonElement>('button[title="App Menu"]')?.click();
    });
    await browser.pause(300);
    await browser.execute(() => {
      document.querySelector<HTMLButtonElement>('[data-testid="nav-mods"]')?.click();
    });
    await $(`[data-object-id="${huTao.id}"]`).waitForClickable({ timeout: WAIT });
    await $(`[data-object-id="${huTao.id}"]`).click();
    await $('[data-testid="folder-grid"]').waitForDisplayed({ timeout: WAIT });
    await $(
      '//*[@data-testid="folder-grid"]//*[@role="gridcell"][.//h3[@title="Afterlife Riff Hu Tao"]]',
    ).click();
    await browser.pause(400);
    await browser.execute(() => {
      document.querySelector<HTMLButtonElement>('button[title="Mods Studio"]')?.click();
    });
    await $('dialog[aria-label="Mods Studio"]').waitForDisplayed({ timeout: WAIT });
    await browser.pause(3500);
    const getFace = await $('//dialog[@aria-label="Mods Studio"]//button[contains(., "Get Face")]');
    if (await getFace.isExisting()) {
      await getFace.click();
      await browser.pause(6000);
    }
    await browser.execute(() => {
      const front = Array.from(
        document.querySelectorAll<HTMLButtonElement>('dialog[aria-label="Mods Studio"] button'),
      ).find((b) => b.textContent?.trim() === 'Front');
      front?.click();
      document.querySelectorAll('.toast, [data-sonner-toaster], [role="status"]').forEach((el) => {
        (el as HTMLElement).style.display = 'none';
      });
    });
    await browser.pause(600);
    const shapeBtn = await $(
      '//dialog[@aria-label="Mods Studio"]//button[contains(., "Body Shape")]',
    );
    await shapeBtn.click();
    await browser.pause(800);
    await capture('mods-studio-body-shape-before');

    await browser.execute(() => {
      const dialog = document.querySelector('dialog[aria-label="Mods Studio"]');
      const btn = Array.from(dialog?.querySelectorAll<HTMLButtonElement>('button') ?? []).find(
        (b) => b.textContent?.trim() === 'Voluptuous',
      );
      btn?.click();
    });
    await browser.pause(2400);
    await capture('mods-studio-body-shape');
  });

  it('captures Layers & Keys toggle and 3D Lighting Studio vs Sunset compare', async () => {
    this.timeout(120_000);
    await ensureStudioSampleMods();
    const objects = await getObjects(gameId);
    const huTao = objects.find((object) => object.name === 'Hu Tao');
    if (!huTao) throw new Error('Hu Tao sample mod was not found');
    await browser.execute(() => {
      document.querySelector<HTMLButtonElement>('button[title="App Menu"]')?.click();
    });
    await browser.pause(300);
    await browser.execute(() => {
      document.querySelector<HTMLButtonElement>('[data-testid="nav-mods"]')?.click();
    });
    await $(`[data-object-id="${huTao.id}"]`).waitForClickable({ timeout: WAIT });
    await $(`[data-object-id="${huTao.id}"]`).click();
    await $('[data-testid="folder-grid"]').waitForDisplayed({ timeout: WAIT });
    await $(
      '//*[@data-testid="folder-grid"]//*[@role="gridcell"][.//h3[@title="Afterlife Riff Hu Tao"]]',
    ).click();
    await browser.pause(400);

    // 1. Layers & Keys Before (Hat 0) vs After (Hat 1)
    await browser.execute(() => {
      document.querySelector<HTMLButtonElement>('button[title="Mods Studio"]')?.click();
    });
    await $('dialog[aria-label="Mods Studio"]').waitForDisplayed({ timeout: WAIT });
    await browser.pause(3500);
    const getFace = await $('//dialog[@aria-label="Mods Studio"]//button[contains(., "Get Face")]');
    if (await getFace.isExisting()) {
      await getFace.click();
      await browser.pause(6000);
    }
    await browser.execute(() => {
      const front = Array.from(
        document.querySelectorAll<HTMLButtonElement>('dialog[aria-label="Mods Studio"] button'),
      ).find((b) => b.textContent?.trim() === 'Front');
      front?.click();
      document.querySelectorAll('.toast, [data-sonner-toaster], [role="status"]').forEach((el) => {
        (el as HTMLElement).style.display = 'none';
      });
    });
    await browser.pause(500);
    const partsBtn = await $(
      '//dialog[@aria-label="Mods Studio"]//button[contains(., "Layers & Keys")]',
    );
    await partsBtn.click();
    await browser.pause(800);
    await capture('mods-studio-parts');

    // Toggle "hat" to "1" (and "hair" toggle if needed) to visibly change outfit part in 3D
    await browser.execute(() => {
      const dialog = document.querySelector('dialog[aria-label="Mods Studio"]');
      if (!dialog) return;
      const rows = Array.from(dialog.querySelectorAll('div'));
      const hatRow = rows.find(
        (r) =>
          r.textContent?.includes('NO_SHIFT NO_ALT 7') &&
          r.querySelectorAll('button').length >= 2 &&
          r.querySelectorAll('button').length <= 5,
      );
      const opt1 = hatRow
        ? Array.from(hatRow.querySelectorAll<HTMLButtonElement>('button')).find(
            (b) => b.textContent?.trim() === '1',
          )
        : undefined;
      opt1?.click();
    });
    await browser.pause(1800);
    await capture('mods-studio-parts-after');

    // Close Mods Studio
    await browser.execute(() => {
      const dialog = document.querySelector('dialog[aria-label="Mods Studio"]');
      const close = Array.from(dialog?.querySelectorAll<HTMLButtonElement>('button') ?? []).find(
        (b) => b.textContent?.trim() === 'Close',
      );
      close?.click();
    });
    await browser.pause(800);

    // 2. 3D Lighting Studio (Studio vs Sunset)
    await browser.execute(() => {
      const btns = Array.from(document.querySelectorAll<HTMLButtonElement>('button'));
      const view3d = btns.find((b) => /3D View/i.test(b.textContent ?? ''));
      view3d?.click();
    });
    await $('dialog[aria-label="3D Lighting Studio"]').waitForDisplayed({ timeout: WAIT });
    await browser.pause(3500);
    const lightingGetFace = await $(
      '//dialog[@aria-label="3D Lighting Studio"]//button[contains(., "Get Face")]',
    );
    if (await lightingGetFace.isExisting()) {
      await lightingGetFace.click();
      await browser.pause(6000);
    }
    await browser.execute(() => {
      document.querySelectorAll('.toast, [data-sonner-toaster], [role="status"]').forEach((el) => {
        (el as HTMLElement).style.display = 'none';
      });
    });
    await browser.pause(600);
    await capture('viewer-3d-lighting');

    await browser.execute(() => {
      const dialog = document.querySelector('dialog[aria-label="3D Lighting Studio"]');
      const sunset = Array.from(dialog?.querySelectorAll<HTMLButtonElement>('button') ?? []).find(
        (b) => b.textContent?.trim() === 'Sunset',
      );
      sunset?.click();
    });
    await browser.pause(1600);
    await capture('viewer-3d-lighting-sunset');
  });

  it('captures 3D Lighting Look Studio vs Sunset', async () => {
    this.timeout(90_000);
    await ensureStudioSampleMods();
    const objects = await getObjects(gameId);
    const huTao = objects.find((object) => object.name === 'Hu Tao');
    if (!huTao) throw new Error('Hu Tao sample mod was not found');
    await browser.execute(() => {
      document.querySelector<HTMLButtonElement>('button[title="App Menu"]')?.click();
    });
    await browser.pause(300);
    await browser.execute(() => {
      document.querySelector<HTMLButtonElement>('[data-testid="nav-mods"]')?.click();
    });
    await $(`[data-object-id="${huTao.id}"]`).waitForClickable({ timeout: WAIT });
    await $(`[data-object-id="${huTao.id}"]`).click();
    await $('[data-testid="folder-grid"]').waitForDisplayed({ timeout: WAIT });
    await $(
      '//*[@data-testid="folder-grid"]//*[@role="gridcell"][.//h3[@title="Afterlife Riff Hu Tao"]]',
    ).click();
    await browser.pause(400);
    await browser.execute(() => {
      const btns = Array.from(document.querySelectorAll<HTMLButtonElement>('button'));
      const view3d = btns.find((b) => /3D View/i.test(b.textContent ?? ''));
      view3d?.click();
    });
    await $('dialog[aria-label="3D Lighting Studio"]').waitForDisplayed({ timeout: WAIT });
    await browser.pause(3500);
    const lightingGetFace = await $(
      '//dialog[@aria-label="3D Lighting Studio"]//button[contains(., "Get Face")]',
    );
    if (await lightingGetFace.isExisting()) {
      await lightingGetFace.click();
      await browser.pause(6000);
    }
    await browser.execute(() => {
      const dialog = document.querySelector('dialog[aria-label="3D Lighting Studio"]');
      const look = Array.from(dialog?.querySelectorAll<HTMLButtonElement>('button') ?? []).find(
        (b) => b.textContent?.trim() === 'Look',
      );
      look?.click();
      document.querySelectorAll('.toast, [data-sonner-toaster], [role="status"]').forEach((el) => {
        (el as HTMLElement).style.display = 'none';
      });
    });
    await browser.pause(700);
    await capture('viewer-3d-lighting');

    await browser.execute(() => {
      const dialog = document.querySelector('dialog[aria-label="3D Lighting Studio"]');
      const sunset = Array.from(dialog?.querySelectorAll<HTMLButtonElement>('button') ?? []).find(
        (b) => b.textContent?.trim() === 'Sunset',
      );
      sunset?.click();
    });
    await browser.pause(1500);
    await capture('viewer-3d-lighting-sunset');
  });
});
