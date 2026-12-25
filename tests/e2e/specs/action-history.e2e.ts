import { browser, $, expect } from '@wdio/globals';
import fs from 'node:fs/promises';
import { existsSync } from 'node:fs';
import path from 'node:path';
import {
  addMockMod,
  createMockGame,
  scheduleMockGameRemoval,
  type MockGame,
} from '../support/fixtures.js';
import { seedGameAndOpenDashboard } from '../support/app.js';
import { getObjects, waitForWorkspaceCoreReady } from '../support/data.js';
import { invokeInApp } from '../support/ipc.js';
import type {
  ActionCheckpointSummary,
  ActionHistoryPage,
  BulkResult,
  CheckpointRestorePreview,
  CollectionRevisionSummary,
  CollectionSummary,
  DeleteModResult,
  IniBackupDiff,
  RenameResult,
  UndoActionResult,
  UndoPreviewReport,
} from '../../../src/shared/api/tauri/bindings.gen.js';

const E2E_IDENTIFIER = 'com.reynalivan.emmm.e2e';

async function openHistoryView(): Promise<void> {
  const menuBtn = await $('button[title="App Menu"]');
  await menuBtn.waitForDisplayed({ timeout: 15_000 });
  await menuBtn.click();
  const navHistory = await $('[data-testid="nav-history"]');
  await navHistory.waitForDisplayed({ timeout: 10_000 });
  await navHistory.click();
  const heading = await $('h1*=History');
  await heading.waitForDisplayed({ timeout: 15_000 });
}

describe('Action History, Undo, Recycle Bin Restore & Checkpoints (native)', () => {
  let game: MockGame;
  let gameId: string;
  let modAPath: string;
  let modBPath: string;
  let targetObjectId: string;

  before(async () => {
    expect(await invokeInApp<string>('plugin:app|identifier')).toBe(E2E_IDENTIFIER);
    game = await createMockGame('ActionHistory');
    modAPath = await addMockMod(game, 'SourceObj', 'AlphaMod');
    modBPath = await addMockMod(game, 'SourceObj', 'BetaMod');
    await addMockMod(game, 'TargetObj', 'ExistingMod');
    // Seed a backup file for LCS diff verification.
    await fs.writeFile(
      path.join(modAPath, 'mod.ini'),
      '[TextureOverrideMockMod]\nhash = 0123456789abcdef\n',
    );
    await fs.writeFile(
      path.join(modAPath, 'mod.ini.bak'),
      '; leading comment\n[TextureOverrideMockMod]\nhash = 0123456789abcdef\n',
    );

    gameId = await seedGameAndOpenDashboard(game);
    await waitForWorkspaceCoreReady(gameId);
    const objects = await getObjects(gameId);
    const target = objects.find((o) => o.name === 'TargetObj');
    if (!target) {
      throw new Error(`TargetObj missing from indexed objects: ${JSON.stringify(objects)}`);
    }
    targetObjectId = target.id;
  });

  after(() => {
    if (game) scheduleMockGameRemoval(game);
  });

  it('verifies LCS INI backup diff without false trailing shifts', async () => {
    const diff = await invokeInApp<IniBackupDiff>('diff_ini_backup', {
      gameId,
      folderPath: modAPath,
      fileName: 'mod.ini',
      generation: 0,
    });
    const added = diff.lines.filter((line) => line.kind === 'added');
    const removed = diff.lines.filter((line) => line.kind === 'removed');
    expect(added.length).toBe(1);
    expect(added[0].content).toBe('; leading comment');
    expect(removed.length).toBe(0);
    expect(diff.live_hash.length).toBeGreaterThan(0);
  });

  it('records Rename -> Undo -> Redo -> Undo and restores the original folder on disk', async () => {
    const renamed = await invokeInApp<RenameResult>('rename_mod_folder', {
      folderPath: modAPath,
      newName: 'AlphaRenamed',
      gameId,
      recoveryId: null,
    });
    expect(renamed.history_id).toBeTruthy();
    expect(existsSync(renamed.new_path)).toBe(true);
    expect(existsSync(modAPath)).toBe(false);

    const preview = await invokeInApp<UndoPreviewReport>('preview_undo_history_action', {
      historyId: renamed.history_id,
    });
    expect(preview.can_undo).toBe(true);
    expect(preview.blockers.length).toBe(0);

    const undone = await invokeInApp<UndoActionResult>('undo_history_action', {
      historyId: renamed.history_id,
      options: { allow_partial: false, skip_missing_recycle_bin: false },
    });
    expect(undone.reverted_count).toBe(1);
    expect(existsSync(modAPath)).toBe(true);
    expect(existsSync(renamed.new_path)).toBe(false);

    const redoPreview = await invokeInApp<UndoPreviewReport>('preview_redo_history_action', {
      historyId: renamed.history_id,
    });
    expect(redoPreview.can_undo).toBe(true);
    expect(redoPreview.blockers.length).toBe(0);

    const redone = await invokeInApp<UndoActionResult>('redo_history_action', {
      historyId: renamed.history_id,
      options: { allow_partial: false, skip_missing_recycle_bin: false },
    });
    expect(redone.reverted_count).toBe(1);
    expect(existsSync(renamed.new_path)).toBe(true);
    expect(existsSync(modAPath)).toBe(false);

    const reUndone = await invokeInApp<UndoActionResult>('undo_history_action', {
      historyId: renamed.history_id,
      options: { allow_partial: false, skip_missing_recycle_bin: false },
    });
    expect(reUndone.reverted_count).toBe(1);
    expect(existsSync(modAPath)).toBe(true);
    expect(existsSync(renamed.new_path)).toBe(false);
  });

  it('records Move -> Undo and returns the mod to its original object folder', async () => {
    const moved = await invokeInApp<BulkResult>('move_mods_to_object', {
      input: {
        game_id: gameId,
        folder_paths: [modBPath],
        target_object_id: targetObjectId,
        target_subpath: null,
        status: null,
      },
      recoveryIds: null,
    });
    expect(moved.history_id).toBeTruthy();
    expect(moved.path_rewrites.length).toBe(1);
    const movedPath = moved.path_rewrites[0].new_path;
    expect(existsSync(movedPath)).toBe(true);
    expect(existsSync(modBPath)).toBe(false);

    const undone = await invokeInApp<UndoActionResult>('undo_history_action', {
      historyId: moved.history_id,
      options: { allow_partial: false, skip_missing_recycle_bin: false },
    });
    expect(undone.reverted_count).toBe(1);
    expect(existsSync(modBPath)).toBe(true);
    expect(existsSync(movedPath)).toBe(false);
  });

  it('records Delete -> OS Recycle Bin -> deterministic Undo restore', async () => {
    const deleted = await invokeInApp<DeleteModResult>('delete_mod', {
      path: modAPath,
      gameId,
      recoveryId: null,
    });
    expect(deleted.history_id).toBeTruthy();
    expect(existsSync(modAPath)).toBe(false);

    const preview = await invokeInApp<UndoPreviewReport>('preview_undo_history_action', {
      historyId: deleted.history_id,
    });
    expect(preview.can_undo).toBe(true);
    expect(preview.planned_steps[0]?.requires_recycle_bin).toBe(true);
    expect(preview.planned_steps[0]?.recycle_bin_found).toBe(true);

    const undone = await invokeInApp<UndoActionResult>('undo_history_action', {
      historyId: deleted.history_id,
      options: { allow_partial: false, skip_missing_recycle_bin: false },
    });
    expect(undone.reverted_count).toBe(1);
    expect(existsSync(modAPath)).toBe(true);
    expect(existsSync(path.join(modAPath, 'mod.ini'))).toBe(true);
  });

  it('records Toggle -> Undo and restores the enabled folder state on disk', async () => {
    const toggled = await invokeInApp<BulkResult>('bulk_toggle_mods', {
      gameId,
      paths: [modAPath],
      enable: false,
      operationId: `e2e-toggle-${Date.now()}`,
      intentRevision: null,
      expectedIdentities: null,
      recoveryIds: null,
    });
    expect(toggled.history_id).toBeTruthy();
    const disabledPath = path.join(path.dirname(modAPath), `DISABLED ${path.basename(modAPath)}`);
    expect(existsSync(disabledPath)).toBe(true);
    expect(existsSync(modAPath)).toBe(false);

    const undone = await invokeInApp<UndoActionResult>('undo_history_action', {
      historyId: toggled.history_id,
      options: { allow_partial: false, skip_missing_recycle_bin: false },
    });
    expect(undone.reverted_count).toBe(1);
    expect(existsSync(modAPath)).toBe(true);
    expect(existsSync(disabledPath)).toBe(false);
  });

  it('blocks restoring a revision for a locked collection', async () => {
    const col = await invokeInApp<CollectionSummary>('create_collection', {
      gameId,
      name: 'E2E Locked Preset',
      saveMode: null,
      sourceCollectionId: null,
    });
    await invokeInApp<CollectionSummary>('save_collection_changes', {
      gameId,
      collectionId: col.id,
      confirmRemoveMissing: true,
    });
    await invokeInApp<CollectionSummary>('set_collection_locked', {
      gameId,
      collectionId: col.id,
      isLocked: true,
    });

    const revisions = await invokeInApp<CollectionRevisionSummary[]>('list_collection_revisions', {
      gameId,
      collectionId: col.id,
    });
    expect(revisions.length).toBeGreaterThanOrEqual(1);

    let blocked = false;
    try {
      await invokeInApp('restore_collection_revision', { revisionId: revisions[0].id });
    } catch (error) {
      blocked = String(error).toLowerCase().includes('locked');
    }
    expect(blocked).toBe(true);
  });

  it('persists manual checkpoints across native restart and renders History UI detail drawer', async () => {
    const cp = await invokeInApp<ActionCheckpointSummary>('create_manual_checkpoint', {
      gameId,
      label: 'E2E Persist Checkpoint',
    });
    expect(cp.mod_count).toBeGreaterThanOrEqual(3);

    const preview = await invokeInApp<CheckpointRestorePreview>('preview_checkpoint_restore', {
      checkpointId: cp.id,
    });
    expect(preview.label).toBe('E2E Persist Checkpoint');

    // Restart native process to verify SQLite persistence.
    await browser.reloadSession();
    await browser.url('http://tauri.localhost/');
    await browser.waitUntil(
      () =>
        browser.execute(() => {
          const scope = window as unknown as {
            __TAURI__?: { core?: { invoke?: unknown } };
          };
          return typeof scope.__TAURI__?.core?.invoke === 'function';
        }),
      { timeout: 20_000, timeoutMsg: 'Fresh native process did not expose IPC bridge' },
    );
    expect(await invokeInApp<string>('plugin:app|identifier')).toBe(E2E_IDENTIFIER);
    await $('[data-testid="dashboard-layout"]').waitForDisplayed({ timeout: 20_000 });
    await waitForWorkspaceCoreReady(gameId);

    const checkpointsAfter = await invokeInApp<ActionCheckpointSummary[]>(
      'list_action_checkpoints',
      {
        gameId,
      },
    );
    expect(checkpointsAfter.some((c) => c.label === 'E2E Persist Checkpoint')).toBe(true);

    const historyAfter = await invokeInApp<ActionHistoryPage>('list_action_history', {
      filter: {
        game_id: gameId,
        category: null,
        search: null,
        only_undoable: false,
        limit: 50,
        offset: 0,
      },
    });
    expect(historyAfter.total).toBeGreaterThanOrEqual(3);

    await openHistoryView();
    const detailsBtn = await $('button*=Details');
    await detailsBtn.waitForDisplayed({ timeout: 10_000 });
    await detailsBtn.click();
    await $('[data-testid="history-detail-drawer"]').waitForDisplayed({ timeout: 10_000 });

    const recoveryTab = await $('[role="tab"]*=Recovery');
    await recoveryTab.click();
    const cpRow = await $('span*=E2E Persist Checkpoint');
    await cpRow.waitForDisplayed({ timeout: 10_000 });
  });
});
