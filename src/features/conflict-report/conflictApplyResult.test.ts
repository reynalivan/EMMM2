import { describe, expect, it } from 'vitest';
import type { BulkResult } from '@/shared/api/tauri/bindings.gen';
import { confirmedDisabledPaths, isConflictGroupResolved } from './conflictApplyResult';

describe('conflictApplyResult', () => {
  it('returns confirmed disabled paths normalized across slashes and excludes failures', () => {
    const result = {
      success: ['E:/Games/Mods/Char/ModA/'],
      path_rewrites: [
        {
          old_path: 'E:/Games/Mods/Char/ModB',
          new_path: 'E:/Games/Mods/Char/DISABLED ModB',
        },
      ],
      failures: [
        {
          path: 'E:/Games/Mods/Char/ModC',
          error: { Io: 'locked' },
        },
      ],
    } as unknown as BulkResult;

    const disabled = confirmedDisabledPaths(
      [
        'E:\\Games\\Mods\\Char\\ModA',
        'e:/games/mods/char/modb\\',
        'E:/Games/Mods/Char/ModC',
        'E:/Games/Mods/Char/ModD',
      ],
      result,
    );

    expect(disabled).toEqual(['E:\\Games\\Mods\\Char\\ModA', 'e:/games/mods/char/modb\\']);
  });

  it('detects whether a conflict group is resolved against remaining groups', () => {
    expect(
      isConflictGroupResolved(['A', 'B'], [{ modPaths: ['B', 'C'] }, { modPaths: ['C', 'D'] }]),
    ).toBe(true);

    expect(isConflictGroupResolved(['A', 'B'], [{ modPaths: ['A', 'B', 'C'] }])).toBe(false);
  });
});
