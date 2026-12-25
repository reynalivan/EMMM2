import { describe, expect, it } from 'vitest';
import { calculateFolderGridLayout } from './useFolderGridLayout';

describe('calculateFolderGridLayout', () => {
  it('uses wider min width while matching 4:5 thumbnail height in cards3d mode', () => {
    const grid = calculateFolderGridLayout(1000, true, 12, false, false);
    const cards3d = calculateFolderGridLayout(1000, true, 12, false, true);

    expect(cards3d.columnCount).toBeLessThanOrEqual(grid.columnCount);
    expect(cards3d.cardWidth).toBeGreaterThanOrEqual(grid.cardWidth);
    expect(cards3d.cardHeight).toBe(Math.round(cards3d.cardWidth * 1.25) + 92);
    expect(cards3d.rowCount).toBe(Math.ceil(12 / cards3d.columnCount));
  });

  it('keeps list layout single column regardless of cards3d flag', () => {
    const list = calculateFolderGridLayout(1000, false, 10, false, true);
    expect(list.columnCount).toBe(1);
    expect(list.rowCount).toBe(10);
  });
});
