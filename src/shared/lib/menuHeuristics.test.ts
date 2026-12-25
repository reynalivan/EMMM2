import { describe, expect, it } from 'vitest';
import { autoCols, normalizeIconKeywords, suggestIconKey } from './menuHeuristics';

describe('menuHeuristics', () => {
  it('strips trailing digits and splits camelCase / snake_case', () => {
    expect(normalizeIconKeywords('Hair2')).toEqual(['hair']);
    expect(normalizeIconKeywords('Outfit_03')).toEqual(['outfit']);
    expect(normalizeIconKeywords('$CoatToggle2')).toEqual(['coat', 'toggle']);
    expect(normalizeIconKeywords('KeySwapHairStyle1')).toEqual(['hair', 'style']);
  });

  it('picks sensible lucide icon keys from normalized labels', () => {
    expect(suggestIconKey('Hair2')).toBe('scissors');
    expect(suggestIconKey('Outfit_03')).toBe('shirt');
    expect(suggestIconKey('GlowFX1')).toBe('sparkles');
    expect(suggestIconKey('MysteryVar')).toBe('sliders-horizontal');
  });

  it('computes balanced 3:4 autoCols across slot counts', () => {
    expect(autoCols(0)).toBe(1);
    expect(autoCols(1)).toBe(1);
    expect(autoCols(2)).toBeGreaterThanOrEqual(1);
    expect(autoCols(6)).toBe(2);
    expect(autoCols(12)).toBe(3);
    expect(autoCols(30)).toBeLessThanOrEqual(8);
  });
});
