import { describe, expect, it } from 'vitest';
import { resolveDemoCollectionCommand } from './collectionCommands';

describe('resolveDemoCollectionCommand stateful flows', () => {
  it('supports create, update, saveCollectionChanges, restoreLastChanges, clearLastChanges, and deleteCollection', async () => {
    const created = resolveDemoCollectionCommand('createCollection', [
      'demo-zenless',
      'Stream Setup',
      'save_current_state',
      null,
    ]);
    expect(created?.handled).toBe(true);
    const createdValue = await created?.value;
    expect(createdValue).toMatchObject({ name: 'Stream Setup', is_active: true });

    const createdId = (createdValue as { id: string }).id;
    const renamed = await resolveDemoCollectionCommand('updateCollection', [
      'demo-zenless',
      createdId,
      'Stream Renamed',
    ])?.value;
    expect(renamed).toMatchObject({ id: createdId, name: 'Stream Renamed' });

    const missingFailure = resolveDemoCollectionCommand('applyCollection', [
      'demo-zenless',
      'demo-collection-photo',
      false,
    ]);
    await expect(missingFailure?.value).rejects.toMatchObject({ type: 'MissingMods' });

    const appliedPhoto = await resolveDemoCollectionCommand('applyCollection', [
      'demo-zenless',
      'demo-collection-photo',
      true,
    ])?.value;
    expect(appliedPhoto).toMatchObject({ partial_apply: true });

    const runtimeAfterApply = (await resolveDemoCollectionCommand('getCollectionRuntimeState', [
      'demo-zenless',
    ])?.value) as { last_changes: { can_restore: boolean } | null };
    expect(runtimeAfterApply.last_changes?.can_restore).toBe(true);

    const restored = await resolveDemoCollectionCommand('restoreLastChanges', ['demo-zenless'])
      ?.value;
    expect(restored).toBeDefined();

    await resolveDemoCollectionCommand('clearLastChanges', ['demo-zenless'])?.value;
    await resolveDemoCollectionCommand('saveCollectionChanges', ['demo-zenless', createdId])?.value;
    await resolveDemoCollectionCommand('deleteCollection', ['demo-zenless', createdId])?.value;

    const listAfterDelete = (await resolveDemoCollectionCommand('listCollections', ['demo-zenless'])
      ?.value) as Array<{ id: string }>;
    expect(listAfterDelete.some((item) => item.id === createdId)).toBe(false);
  });
});
