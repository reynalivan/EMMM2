import { describe, expect, it } from 'vitest';
import type { DupMemberContext, DupScanGroup, DuplicateSelection } from '@/entities/workspace';
import {
  buildContextMap,
  buildGroupTabCounts,
  buildResolutionRequests,
  calculateReportExactReclaimableBytes,
  calculateSelectionSavingsBytes,
  filterAndSortDuplicateGroups,
  pickRecommendedKeeper,
} from './resolutionRequests';

function group(id: string, paths: string[], confidenceScore = 100): DupScanGroup {
  return {
    groupId: id,
    confidenceScore,
    matchReason: 'test',
    isUnsafe: false,
    signals: [],
    members: paths.map((folderPath) => ({
      modId: null,
      version: 1,
      folderPath,
      displayName: folderPath,
      totalSizeBytes: 0,
      fileCount: 0,
      isSafe: true,
      confidenceScore,
      signals: [],
    })),
  } as unknown as DupScanGroup;
}

describe('buildResolutionRequests', () => {
  it.each([
    [
      ['a', 'b'],
      ['b', 'c'],
      ['c', 'a'],
    ],
    [
      ['a', 'b'],
      ['b', 'c'],
    ],
    [
      ['a', 'b'],
      ['c', 'b'],
    ],
  ])('rejects overlapping destructive choices %j', (...pairs) => {
    const groups = pairs.map((paths, index) => group(`g${index}`, paths));
    const selections = new Map<string, DuplicateSelection>(
      pairs.map((paths, index) => [`g${index}`, { type: 'Keep', targetPath: paths[0] }]),
    );
    expect(() => buildResolutionRequests(selections, groups)).toThrow();
  });

  it('allows a shared keeper and distinct enabled/disabled losers', () => {
    const selections = new Map<string, DuplicateSelection>([
      ['g1', { type: 'Keep', targetPath: 'a' }],
      ['g2', { type: 'Keep', targetPath: 'a' }],
    ]);
    expect(
      buildResolutionRequests(selections, [
        group('g1', ['a', 'b']),
        group('g2', ['a', 'DISABLED b']),
      ]),
    ).toHaveLength(2);
  });

  it('keeps one member by trashing every other member', () => {
    const selections = new Map<string, DuplicateSelection>([
      ['g1', { type: 'Keep', targetPath: 'a' }],
    ]);

    expect(buildResolutionRequests(selections, [group('g1', ['a', 'b', 'c'])])).toEqual([
      { groupId: 'g1', action: 'keepA', folderA: 'a', folderB: 'b' },
      { groupId: 'g1', action: 'keepA', folderA: 'a', folderB: 'c' },
    ]);
  });

  it('whitelists every pair when the group is ignored', () => {
    const selections = new Map<string, DuplicateSelection>([['g1', { type: 'Ignore' }]]);

    expect(buildResolutionRequests(selections, [group('g1', ['a', 'b', 'c'])])).toEqual([
      { groupId: 'g1', action: 'ignore', folderA: 'a', folderB: 'b' },
      { groupId: 'g1', action: 'ignore', folderA: 'a', folderB: 'c' },
      { groupId: 'g1', action: 'ignore', folderA: 'b', folderB: 'c' },
    ]);
  });

  it('skips groups the user did not decide on', () => {
    const selections = new Map<string, DuplicateSelection>([['g1', null]]);

    expect(
      buildResolutionRequests(selections, [group('g1', ['a', 'b']), group('g2', ['c', 'd'])]),
    ).toEqual([]);
  });

  it('drops a Keep whose target is no longer part of the group', () => {
    const selections = new Map<string, DuplicateSelection>([
      ['g1', { type: 'Keep', targetPath: 'gone' }],
    ]);

    expect(buildResolutionRequests(selections, [group('g1', ['a', 'b'])])).toEqual([]);
  });

  it('emits nothing for a single-member group kept as-is', () => {
    const selections = new Map<string, DuplicateSelection>([
      ['g1', { type: 'Keep', targetPath: 'a' }],
    ]);

    expect(buildResolutionRequests(selections, [group('g1', ['a'])])).toEqual([]);
  });

  it('builds destructive requests for an inexact group after explicit selection', () => {
    const selections = new Map<string, DuplicateSelection>([
      ['g1', { type: 'Keep', targetPath: 'a' }],
    ]);

    expect(buildResolutionRequests(selections, [group('g1', ['a', 'b'], 85)])).toEqual([
      { groupId: 'g1', action: 'keepA', folderA: 'a', folderB: 'b' },
    ]);
  });

  it('expands Hardlink selections for 100%-exact groups and ignores non-exact Hardlink', () => {
    const selections = new Map<string, DuplicateSelection>([
      ['g1', { type: 'Hardlink', targetPath: 'a' }],
      ['g2', { type: 'Hardlink', targetPath: 'c' }],
    ]);

    expect(
      buildResolutionRequests(selections, [
        group('g1', ['a', 'b', 'c'], 100),
        group('g2', ['c', 'd'], 85),
      ]),
    ).toEqual([
      { groupId: 'g1', action: 'hardlink', folderA: 'a', folderB: 'b' },
      { groupId: 'g1', action: 'hardlink', folderA: 'a', folderB: 'c' },
    ]);
  });

  it('picks safest keeper prioritizing collections, enabled state, and calculates savings', () => {
    const gExact: DupScanGroup = {
      ...group('g-exact', ['D:\\Mods\\DISABLED ModA', 'D:\\Mods\\ModB'], 100),
      members: [
        {
          modId: 'mod-disabled',
          version: 1,
          folderPath: 'D:\\Mods\\DISABLED ModA',
          displayName: 'ModA',
          totalSizeBytes: 5000,
          fileCount: 3,
          isSafe: true,
          confidenceScore: 100,
          signals: [],
        },
        {
          modId: 'mod-col',
          version: 1,
          folderPath: 'D:\\Mods\\ModB',
          displayName: 'ModB',
          totalSizeBytes: 5000,
          fileCount: 3,
          isSafe: true,
          confidenceScore: 100,
          signals: [],
        },
      ],
    };
    const contexts: DupMemberContext[] = [
      { folderKey: 'd:/mods/modb', modId: 'mod-col', collectionNames: ['Main'] },
    ];
    const map = buildContextMap(contexts);
    const keeper = pickRecommendedKeeper(gExact, map);
    expect(keeper?.folderPath).toBe('D:\\Mods\\ModB');
    expect(calculateReportExactReclaimableBytes([gExact, group('g-inexact', ['x', 'y'], 80)])).toBe(
      5000,
    );
    expect(
      calculateSelectionSavingsBytes(
        new Map([['g-exact', { type: 'Hardlink', targetPath: 'D:\\Mods\\ModB' }]]),
        [gExact],
      ),
    ).toBe(5000);
  });

  it('filters by Safe Mode, search, confidence tab, counts tabs, and sorts by savings descending', () => {
    const smallExact: DupScanGroup = {
      ...group('g-small', ['Alpha A', 'Alpha B'], 100),
      members: group('g-small', ['Alpha A', 'Alpha B'], 100).members.map((m) => ({
        ...m,
        totalSizeBytes: 100,
      })),
    };
    const bigExact: DupScanGroup = {
      ...group('g-big', ['Zeta A', 'Zeta B'], 100),
      members: group('g-big', ['Zeta A', 'Zeta B'], 100).members.map((m) => ({
        ...m,
        totalSizeBytes: 9000,
      })),
    };
    const unsafeMed: DupScanGroup = {
      ...group('g-unsafe', ['NSFW A', 'NSFW B'], 85),
      isUnsafe: true,
    };

    const result = filterAndSortDuplicateGroups([smallExact, bigExact, unsafeMed], {
      confidenceFilter: 'all',
      searchQuery: '',
      sortMode: 'savings_desc',
      hideUnsafe: true,
    });
    expect(result.hiddenUnsafeCount).toBe(1);
    expect(result.visibleGroups.map((g) => g.groupId)).toEqual(['g-big', 'g-small']);
    expect(buildGroupTabCounts(result.safeGroups)).toEqual({
      all: 2,
      high: 2,
      medium: 0,
      low: 0,
    });

    const searched = filterAndSortDuplicateGroups([smallExact, bigExact], {
      confidenceFilter: 'high',
      searchQuery: 'zeta',
      sortMode: 'name_asc',
      hideUnsafe: false,
    });
    expect(searched.visibleGroups.map((g) => g.groupId)).toEqual(['g-big']);
  });
});
