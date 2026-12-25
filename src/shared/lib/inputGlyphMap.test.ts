import { describe, expect, it } from 'vitest';
import { resolveInputGlyph, splitInputChord } from './inputGlyphMap';

describe('inputGlyphMap', () => {
  it('maps buttons across controller styles', () => {
    expect(resolveInputGlyph('A', 'xbox').label).toBe('A');
    expect(resolveInputGlyph('A', 'playstation').label).toBe('×');
    expect(resolveInputGlyph('LB', 'playstation').label).toBe('L1');
    expect(resolveInputGlyph('Back', 'switch').label).toBe('−');
    expect(resolveInputGlyph('Start', 'steam_deck').label).toBe('Menu');
  });

  it('falls back cleanly for keyboard tokens', () => {
    expect(resolveInputGlyph('Alt', 'xbox')).toEqual({
      label: 'ALT',
      ariaLabel: 'Key ALT',
      kind: 'key',
    });
  });

  it('splits combo strings cleanly', () => {
    expect(splitInputChord('Back + Start')).toEqual(['Back', 'Start']);
    expect(splitInputChord('Alt+W')).toEqual(['Alt', 'W']);
  });
});
