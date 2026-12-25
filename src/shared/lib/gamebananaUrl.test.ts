import { describe, expect, it } from 'vitest';
import { buildCanonicalGameBananaModUrl, parseGameBananaModUrl } from './gamebananaUrl';

describe('parseGameBananaModUrl', () => {
  it('parses valid GameBanana mod URLs and numeric IDs', () => {
    expect(parseGameBananaModUrl('512345')).toBe(512345);
    expect(parseGameBananaModUrl('https://gamebanana.com/mods/512345')).toBe(512345);
    expect(parseGameBananaModUrl('https://www.gamebanana.com/mods/600123?post=9#files')).toBe(
      600123,
    );
    expect(parseGameBananaModUrl('https://gamebanana.com/m/42')).toBe(42);
    expect(buildCanonicalGameBananaModUrl(42)).toBe('https://gamebanana.com/mods/42');
  });

  it('rejects non-https, invalid hosts, wrong sections, credentials, and zero', () => {
    expect(parseGameBananaModUrl('')).toBeNull();
    expect(parseGameBananaModUrl('0')).toBeNull();
    expect(parseGameBananaModUrl('http://gamebanana.com/mods/512345')).toBeNull();
    expect(parseGameBananaModUrl('https://evil.example/mods/512345')).toBeNull();
    expect(parseGameBananaModUrl('https://gamebanana.com/tools/123')).toBeNull();
    expect(parseGameBananaModUrl('https://user@gamebanana.com/mods/123')).toBeNull();
    expect(parseGameBananaModUrl('javascript:alert(1)')).toBeNull();
  });
});
