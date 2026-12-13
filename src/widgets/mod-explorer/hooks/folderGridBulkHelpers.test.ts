import { describe, expect, it } from 'vitest';
import { sameToggleSelection, type ToggleExecutionSnapshot } from './folderGridBulkHelpers';

function makeSnapshot(overrides?: Partial<ToggleExecutionSnapshot>): ToggleExecutionSnapshot {
  return {
    action: { kind: 'toggle', enable: true } as ToggleExecutionSnapshot['action'],
    execution: {
      gameId: 'game-1',
      selection: {
        listing_revision: 'rev-1',
        query: {
          search: null,
        } as unknown as ToggleExecutionSnapshot['execution']['selection']['query'],
        selection: {
          mode: 'explicit',
          paths: ['E:/Mods/Char/ModA'],
        },
      },
    },
    overlayPaths: ['E:/Mods/Char/ModA'],
    selectionIdentity: {
      mode: 'explicit',
      paths: new Set(['E:/Mods/Char/ModA']),
    },
    listingRevision: 'rev-1',
    expectedIdentities: [['E:/Mods/Char/ModA', 'id-1']],
    ...overrides,
  };
}

describe('folderGridBulkHelpers', () => {
  it('compares toggle selection equality by game, query, mode, and path sets', () => {
    const base = makeSnapshot();
    expect(sameToggleSelection(base, makeSnapshot())).toBe(true);
    expect(
      sameToggleSelection(
        base,
        makeSnapshot({
          execution: { ...base.execution, gameId: 'game-2' },
        }),
      ),
    ).toBe(false);
  });
});
