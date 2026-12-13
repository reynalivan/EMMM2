import { act, renderHook } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { useRangeSelection } from './useRangeSelection';

describe('useRangeSelection', () => {
  const items = [{ id: 'a' }, { id: 'b' }, { id: 'c' }, { id: 'd' }];

  it('computes inclusive forward and reverse ranges and handles missing anchors', () => {
    const { result, rerender } = renderHook(
      ({ list }: { list: { id: string }[] }) => useRangeSelection(list, (item) => item.id),
      { initialProps: { list: items } },
    );

    expect(result.current.getRange('c')).toBeNull();

    act(() => result.current.setAnchorId('c'));
    expect(result.current.getRange('a')).toEqual(['a', 'b', 'c']);
    expect(result.current.getRange('d')).toEqual(['c', 'd']);
    expect(result.current.getRange('missing')).toBeNull();

    rerender({ list: [{ id: 'a' }, { id: 'd' }] });
    expect(result.current.getRange('d')).toBeNull();
  });
});
