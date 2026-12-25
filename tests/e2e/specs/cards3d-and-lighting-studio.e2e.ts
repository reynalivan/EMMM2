import { $, browser, expect } from '@wdio/globals';
import fs from 'node:fs/promises';
import path from 'node:path';
import {
  addMockMod,
  createMockGame,
  scheduleMockGameRemoval,
  type MockGame,
} from '../support/fixtures.js';
import { gotoWorkspaceView, seedGameAndOpenDashboard } from '../support/app.js';
import { reconcile, waitForWorkspaceCoreReady } from '../support/data.js';
import { invokeInApp } from '../support/ipc.js';
import { clickWhenClickable, waitForVisibleElement, xpathText } from '../support/ui.js';
import type { Mod3dManifest } from '../../../src/shared/api/tauri/bindings.gen.js';

const UI_TIMEOUT = 15_000;
const CASE_TIMEOUT = 90_000;
const OBJECT_NAME = 'QA Object';
const MOD_NAME = 'QA Cards3D Mod';

function buildGimiPositionVb(): Buffer {
  const buf = Buffer.alloc(3 * 40);
  const verts = [
    [0, 0, 0, 0, 0, 1],
    [1, 0, 0, 0, 0, 1],
    [0, 1, 0, 0, 0, 1],
  ];
  verts.forEach((v, i) => {
    v.forEach((val, c) => buf.writeFloatLE(val, i * 40 + c * 4));
  });
  return buf;
}

function buildGimiTexcoordVb(): Buffer {
  const buf = Buffer.alloc(3 * 20);
  const uvs = [
    [0.1, 0.1],
    [0.9, 0.1],
    [0.1, 0.9],
  ];
  uvs.forEach(([u, v], i) => {
    const base = i * 20;
    buf[base] = 255;
    buf[base + 1] = 128;
    buf[base + 2] = 128;
    buf[base + 3] = 50;
    buf.writeFloatLE(u, base + 4);
    buf.writeFloatLE(v, base + 8);
    buf.writeFloatLE(0.5, base + 12);
    buf.writeFloatLE(0.5, base + 16);
  });
  return buf;
}

function buildMinimalTriangleIb(): Buffer {
  const buf = Buffer.alloc(3 * 4);
  buf.writeUInt32LE(0, 0);
  buf.writeUInt32LE(1, 4);
  buf.writeUInt32LE(2, 8);
  return buf;
}

function buildDx10RgbaDds(): Buffer {
  // 128B DDS header + 20B DX10 header + 4x4 RGBA8_UNORM (64B) solid coral pixels.
  const buf = Buffer.alloc(148 + 4 * 4 * 4);
  buf.write('DDS ', 0, 'ascii');
  buf.writeUInt32LE(124, 4); // dwSize
  buf.writeUInt32LE(0x1007, 8); // DDSD_CAPS | HEIGHT | WIDTH | PIXELFORMAT
  buf.writeUInt32LE(4, 12); // height
  buf.writeUInt32LE(4, 16); // width
  buf.writeUInt32LE(16, 20); // pitch
  buf.writeUInt32LE(1, 28); // mipMapCount
  buf.writeUInt32LE(32, 76); // ddspf.dwSize
  buf.writeUInt32LE(0x4, 80); // DDPF_FOURCC
  buf.write('DX10', 84, 'ascii');
  buf.writeUInt32LE(0x1000, 108); // DDSCAPS_TEXTURE
  buf.writeUInt32LE(28, 128); // DXGI_FORMAT_R8G8B8A8_UNORM
  buf.writeUInt32LE(3, 132); // D3D10_RESOURCE_DIMENSION_TEXTURE2D
  buf.writeUInt32LE(1, 140); // arraySize
  for (let i = 0; i < 16; i += 1) {
    const off = 148 + i * 4;
    buf[off] = 240;
    buf[off + 1] = 96;
    buf[off + 2] = 64;
    buf[off + 3] = 255;
  }
  return buf;
}

describe('Explorer 3D Card view mode and Lighting Studio on owned fixture', function () {
  this.timeout(CASE_TIMEOUT);

  let game: MockGame | null = null;
  let gameId = '';
  let modPath = '';

  before(async function () {
    game = await createMockGame('cards3d');
    modPath = await addMockMod(game, OBJECT_NAME, MOD_NAME);
    await fs.writeFile(
      path.join(modPath, 'mod.ini'),
      [
        '[Constants]',
        'global persist $Hair = 1',
        '',
        '[KeySwapHair]',
        'key = 9',
        'type = cycle',
        '$Hair = 0,1',
        '',
        '[TextureOverrideQAPosition]',
        'hash = 11111111',
        'vb0 = ResourceQAPosition',
        '',
        '[TextureOverrideQATexcoord]',
        'hash = 22222222',
        'vb1 = ResourceQATexcoord',
        '',
        '[TextureOverrideQAIB]',
        'hash = 33333333',
        'handling = skip',
        'drawindexed = auto',
        '',
        '[TextureOverrideQAHead]',
        'hash = 33333333',
        'ib = ResourceQAHeadIB',
        'ps-t0 = ResourceQADiffuse',
        'if $Hair == 0',
        'drawindexed = 3,0,0',
        'else',
        'drawindexed = 3,0,0',
        'endif',
        '',
        '[ResourceQAHeadIB]',
        'type = Buffer',
        'format = DXGI_FORMAT_R32_UINT',
        'filename = body.ib',
        '',
        '[ResourceQAPosition]',
        'type = Buffer',
        'stride = 40',
        'filename = pos.buf',
        '',
        '[ResourceQATexcoord]',
        'type = Buffer',
        'stride = 20',
        'filename = tc.buf',
        '',
        '[ResourceQADiffuse]',
        'filename = diffuse.dds',
        '',
      ].join('\n'),
    );
    await fs.writeFile(path.join(modPath, 'pos.buf'), buildGimiPositionVb());
    await fs.writeFile(path.join(modPath, 'tc.buf'), buildGimiTexcoordVb());
    await fs.writeFile(path.join(modPath, 'body.ib'), buildMinimalTriangleIb());
    await fs.writeFile(path.join(modPath, 'diffuse.dds'), buildDx10RgbaDds());

    gameId = await seedGameAndOpenDashboard(game);
    await reconcile(gameId);
    await waitForWorkspaceCoreReady(gameId);
  });

  after(async function () {
    if (game) {
      scheduleMockGameRemoval(game);
    }
  });

  it('switches into cards3d mode, resolves mod3d manifest via IPC, and opens Lighting Studio', async function () {
    await gotoWorkspaceView('mods');
    await waitForVisibleElement('[data-testid="folder-grid"]', UI_TIMEOUT);

    const objectCard = await $(
      `//*[@data-testid="folder-grid"]//*[@role="gridcell"][.//h3[@title=${xpathText(OBJECT_NAME)}]]`,
    );
    await objectCard.waitForDisplayed({ timeout: UI_TIMEOUT });
    await objectCard.doubleClick();

    const viewCards3dBtn = await $('[data-testid="view-cards3d"]');
    await viewCards3dBtn.waitForClickable({ timeout: UI_TIMEOUT });
    await viewCards3dBtn.click();
    await expect(viewCards3dBtn).toHaveAttribute('aria-pressed', 'true');

    const card3d = await $(
      `//*[@data-testid="folder-card-3d"][.//h3[@title=${xpathText(MOD_NAME)}]]`,
    );
    await card3d.waitForDisplayed({ timeout: UI_TIMEOUT });

    const manifest = await invokeInApp<Mod3dManifest>('resolve_mod_3d_manifest_cmd', {
      gameId,
      folderPath: modPath,
    });
    expect(manifest.profile_id).toBe('gimi_toon');
    expect(manifest.toggles?.length).toBe(1);
    expect(manifest.toggles?.[0].var_name).toBe('$hair');
    expect(manifest.draws.length).toBe(2);
    expect(manifest.draws[0].vertex_buffer?.rel_path).toBe('pos.buf');
    expect(manifest.draws[0].texcoord_buffer?.rel_path).toBe('tc.buf');
    expect(manifest.draws[0].index_count).toBe(3);
    expect(manifest.textures.length).toBeGreaterThanOrEqual(1);

    const decodedPngPath = await invokeInApp<string>('resolve_mod_3d_texture_preview_cmd', {
      gameId,
      folderPath: modPath,
      relPath: manifest.textures[0].rel_path,
      maxDimension: 1024,
      fixZeroAlpha: true,
    });
    expect(decodedPngPath.toLowerCase()).toContain('mod3d-textures');

    const loadedTexSize = await browser.executeAsync(
      (pngPath: string, done: (res: unknown) => void) => {
        const tauri = (
          window as unknown as {
            __TAURI_INTERNALS__?: { convertFileSrc?: (path: string, protocol?: string) => string };
          }
        ).__TAURI_INTERNALS__;
        const url = tauri?.convertFileSrc?.(pngPath, 'asset');
        if (!url) {
          done({ ok: false, err: 'missing convertFileSrc' });
          return;
        }
        const img = new Image();
        img.crossOrigin = 'anonymous';
        img.onload = () => done({ ok: true, width: img.naturalWidth, height: img.naturalHeight });
        img.onerror = () => done({ ok: false, url });
        img.src = url;
      },
      decodedPngPath,
    );
    expect(loadedTexSize).toEqual({ ok: true, width: 4, height: 4 });

    await card3d.moveTo();
    await clickWhenClickable('[data-testid="folder-card-3d-expand"]', UI_TIMEOUT);

    const studioDialog = await $('//dialog[@open]');
    await studioDialog.waitForDisplayed({ timeout: UI_TIMEOUT });

    const studioCanvas = await $('//dialog[@open]//canvas');
    await studioCanvas.waitForDisplayed({ timeout: UI_TIMEOUT });
    const canvasSize = await studioCanvas.getSize();
    expect(canvasSize.width).toBeGreaterThan(100);
    expect(canvasSize.height).toBeGreaterThan(100);

    const togglesTab = await $(
      `//dialog[@open]//*[@role="tab" and contains(normalize-space(.), ${xpathText('Toggles')})]`,
    );
    await togglesTab.waitForClickable({ timeout: UI_TIMEOUT });
    await togglesTab.click();
    const toggleValBtn = await $(`//dialog[@open]//button[normalize-space(.)=${xpathText('0')}]`);
    await toggleValBtn.waitForClickable({ timeout: UI_TIMEOUT });
    await toggleValBtn.click();
    await expect(toggleValBtn).toHaveAttribute('aria-pressed', 'true');

    const backCamBtn = await $(`//dialog[@open]//button[normalize-space(.)=${xpathText('Back')}]`);
    await backCamBtn.waitForClickable({ timeout: UI_TIMEOUT });
    await backCamBtn.click();

    const lightingTab = await $(
      `//dialog[@open]//*[@role="tab" and contains(normalize-space(.), ${xpathText('Lighting')})]`,
    );
    await lightingTab.click();
    const sunsetPreset = await $(
      `//dialog[@open]//button[normalize-space(.)=${xpathText('Sunset')}]`,
    );
    await sunsetPreset.waitForClickable({ timeout: UI_TIMEOUT });
    await sunsetPreset.click();
    await expect(sunsetPreset).toHaveAttribute('aria-pressed', 'true');

    await browser.keys('Escape');
    await browser.waitUntil(async () => !(await studioDialog.isDisplayed().catch(() => false)), {
      timeout: UI_TIMEOUT,
      timeoutMsg: 'Lighting Studio dialog did not close on Escape',
    });
  });
});
