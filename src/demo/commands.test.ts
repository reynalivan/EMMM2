import { describe, expect, it } from 'vitest';
import { resolveDemoCommand } from './commands';

describe('demo Mod Inbox commands', () => {
  it('supports batch review, item skip, cancellation, processed deletion, and path updates', () => {
    const updatedSettings = resolveDemoCommand('setModInboxPath', [
      'demo-zenless',
      'D:\\Inbox\\Zenless',
    ]);
    expect(updatedSettings.handled).toBe(true);
    expect(resolveDemoCommand('getModInbox', ['demo-zenless']).value).toMatchObject({
      rootPath: 'D:\\Inbox\\Zenless',
    });

    const first = resolveDemoCommand('createModInboxBatch', [
      {
        gameId: 'demo-zenless',
        entryKeys: ['demo-inbox-archive'],
      },
    ]);
    expect(first).toMatchObject({
      handled: true,
      value: {
        id: 'demo-mod-inbox-batch-1',
        status: 'awaiting_review',
        items: [{ status: 'ready' }],
      },
    });

    expect(resolveDemoCommand('cancelImportBatch', ['demo-mod-inbox-batch-1']).handled).toBe(true);
    expect(resolveDemoCommand('getModInbox', ['demo-zenless']).value).toMatchObject({
      readyEntries: [
        { entryKey: 'demo-inbox-archive', pendingBatchId: null },
        { entryKey: 'demo-inbox-folder', pendingBatchId: null },
      ],
    });

    const created = resolveDemoCommand('createModInboxBatch', [
      {
        gameId: 'demo-zenless',
        entryKeys: ['demo-inbox-archive', 'demo-inbox-folder'],
      },
    ]);

    expect(created).toMatchObject({
      handled: true,
      value: {
        id: 'demo-mod-inbox-batch-2',
        status: 'awaiting_review',
        items: [{ status: 'ready' }, { status: 'ready' }],
      },
    });
    expect(resolveDemoCommand('getLatestResumableImportBatch', ['demo-zenless'])).toMatchObject({
      handled: true,
      value: { id: 'demo-mod-inbox-batch-2' },
    });

    const preview = resolveDemoCommand('getImportSourcePreview', [
      'demo-mod-inbox-batch-2:demo-import-demo-inbox-archive',
    ]);
    expect(preview).toMatchObject({ handled: true, value: { fileCount: 4 } });

    const skipped = resolveDemoCommand('setImportItemDecision', [
      {
        itemId: 'demo-mod-inbox-batch-2:demo-import-demo-inbox-folder',
        decision: 'skip',
        destinationObjectId: null,
        destinationPath: null,
        canonicalEntryKey: null,
        matchedAlias: null,
      },
    ]);
    expect(skipped).toMatchObject({ handled: true, value: { status: 'skipped' } });

    const committed = resolveDemoCommand('commitImportBatch', [
      { batchId: 'demo-mod-inbox-batch-2', itemIds: [] },
    ]);

    expect(committed).toMatchObject({
      handled: true,
      value: { moved: 1, skipped: 1, failed: 0 },
    });
    expect(resolveDemoCommand('getModInbox', ['demo-zenless']).value).toMatchObject({
      readyEntries: [{ entryKey: 'demo-inbox-folder', pendingBatchId: null }],
      processedSources: [
        {
          sourceId: 'demo-mod-inbox-batch-2:demo-import-demo-inbox-archive',
          sourceDeletedAt: null,
        },
      ],
    });

    const afterDelete = resolveDemoCommand('deleteProcessedModInboxSources', [
      {
        gameId: 'demo-zenless',
        sourceIds: ['demo-mod-inbox-batch-2:demo-import-demo-inbox-archive'],
      },
    ]);
    expect(afterDelete.value).toMatchObject({
      processedSources: [
        {
          sourceId: 'demo-mod-inbox-batch-2:demo-import-demo-inbox-archive',
          sourceDeletedAt: expect.any(String),
        },
      ],
    });
  });

  it('supports demo Storage Optimizer inspection, contexts, resolve, and ignore recovery', () => {
    const report = resolveDemoCommand('dupScanGetReport', ['demo-zenless']);
    expect(report).toMatchObject({
      handled: true,
      value: { gameId: 'demo-zenless', totalGroups: 4 },
    });

    const inspection = resolveDemoCommand('dupInspectGroup', [
      'demo-zenless',
      'demo-duplicate-lumina',
    ]);
    expect(inspection).toMatchObject({
      handled: true,
      value: { canHardlink: true, groupId: 'demo-duplicate-lumina' },
    });

    const contexts = resolveDemoCommand('dupScanGetMemberContexts', ['demo-zenless']);
    expect(contexts.handled).toBe(true);
    expect(Array.isArray(contexts.value) ? contexts.value.length : 0).toBeGreaterThan(0);

    const resolved = resolveDemoCommand('dupResolveBatch', [
      [
        {
          groupId: 'demo-duplicate-lumina',
          action: 'hardlink',
          folderA: 'Environment\\Lumina Square\\Recolor',
          folderB: 'Downloads\\Lumina Square Recolor',
        },
        {
          groupId: 'demo-duplicate-hud',
          action: 'ignore',
          folderA: 'UI\\Interface\\Minimal HUD',
          folderB: 'UI\\Interface\\Compact HUD',
        },
      ],
      'demo-zenless',
    ]);
    expect(resolved).toMatchObject({ handled: true, value: { successful: 2, failed: 0 } });
    expect(resolveDemoCommand('dupScanGetReport', ['demo-zenless']).value).toMatchObject({
      totalGroups: 2,
    });
    const ignored = resolveDemoCommand('getIgnoredPairs', ['demo-zenless']).value as Array<{
      id: string;
    }>;
    expect(ignored).toHaveLength(1);
    expect(resolveDemoCommand('removeIgnoredPair', [ignored[0]!.id]).handled).toBe(true);
    expect(resolveDemoCommand('getIgnoredPairs', ['demo-zenless']).value).toEqual([]);

    const internalAssets = resolveDemoCommand('dupScanInternalAssets', ['demo-zenless']).value as
      Array<{ keeperPath: string; duplicatePaths: string[] }> | undefined;
    expect(internalAssets).toHaveLength(1);
    expect(
      resolveDemoCommand('dupHardlinkInternalAsset', [
        'demo-zenless',
        internalAssets![0]!.keeperPath,
        internalAssets![0]!.duplicatePaths,
      ]),
    ).toMatchObject({ handled: true, value: 2 });
    expect(resolveDemoCommand('dupScanInternalAssets', ['demo-zenless']).value).toEqual([]);
  });

  it('handles getObject for known and unknown object ids', () => {
    const found = resolveDemoCommand('getObject', ['demo-scroll-character-01']);
    expect(found.handled).toBe(true);
    expect(found.value).toMatchObject({ id: 'demo-scroll-character-01' });

    const missing = resolveDemoCommand('getObject', ['does-not-exist']);
    expect(missing).toEqual({ handled: true, value: null });
  });

  it('handles INI stash, live state mirror, and preferences parity cleanly', () => {
    expect(resolveDemoCommand('getModPreferences', ['demo-zenless', 'Mod'])).toMatchObject({
      handled: true,
      value: {
        has_stash: false,
        has_live_mirror: false,
        has_orig_backup: false,
      },
    });
    expect(resolveDemoCommand('captureModUserIniStashCmd', ['demo-zenless', 'Mod', false])).toEqual(
      {
        handled: true,
        value: null,
      },
    );
    expect(resolveDemoCommand('restoreModUserIniStashCmd', ['demo-zenless', 'Mod'])).toEqual({
      handled: true,
      value: 0,
    });
    expect(resolveDemoCommand('syncModLiveStateHelperCmd', ['demo-zenless', 'Mod', true])).toEqual({
      handled: true,
      value: [],
    });
  });
});
