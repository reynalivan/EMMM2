import { describe, expect, it, vi } from 'vitest';
import { rankQuickSwitcherItems, type QuickSwitcherItem } from './searchIndex';

const make = (
  partial: Partial<QuickSwitcherItem> & Pick<QuickSwitcherItem, 'id' | 'label'>,
): QuickSwitcherItem => ({
  kind: 'view',
  onSelect: vi.fn(),
  ...partial,
});

describe('rankQuickSwitcherItems', () => {
  it('ranks prefix matches above fuzzy matches and matches keywords', () => {
    const items = [
      make({ id: '1', label: 'Storage Optimizer', keywords: ['dds', 'compress'] }),
      make({ id: '2', label: 'Settings', keywords: ['config'] }),
      make({ id: '3', label: 'Sound Toggle' }),
    ];
    const ranked = rankQuickSwitcherItems(items, 'set');
    expect(ranked[0]?.id).toBe('2');

    const byKeyword = rankQuickSwitcherItems(items, 'dds');
    expect(byKeyword[0]?.id).toBe('1');
  });

  it('filters out unsafe items when Safe Mode is active', () => {
    const items = [
      make({ id: 'safe', label: 'Hero Safe', isSafe: true }),
      make({ id: 'unsafe', label: 'Hero NSFW', isSafe: false }),
    ];
    const ranked = rankQuickSwitcherItems(items, 'hero', { safeModeActive: true });
    expect(ranked.map((item) => item.id)).toEqual(['safe']);
  });
});
