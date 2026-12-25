import { describe, expect, it } from 'vitest';
import { extractSafeHttpsImageUrl } from './imageUrlClipboard';

describe('extractSafeHttpsImageUrl', () => {
  it('accepts safe HTTPS GameBanana CDN and raster image URLs', () => {
    expect(extractSafeHttpsImageUrl('https://images.gamebanana.com/img/ss/mods/6600a1.jpg')).toBe(
      'https://images.gamebanana.com/img/ss/mods/6600a1.jpg',
    );
    expect(extractSafeHttpsImageUrl('https://cdn.example.org/preview.webp?v=2')).toBe(
      'https://cdn.example.org/preview.webp?v=2',
    );
  });

  it('rejects non-HTTPS, credentials, localhost, and non-image webpage URLs', () => {
    expect(extractSafeHttpsImageUrl('http://images.gamebanana.com/img/ss/mods/a.png')).toBeNull();
    expect(extractSafeHttpsImageUrl('https://user:pass@example.com/a.png')).toBeNull();
    expect(extractSafeHttpsImageUrl('https://localhost/preview.png')).toBeNull();
    expect(extractSafeHttpsImageUrl('https://127.0.0.1/preview.png')).toBeNull();
    expect(extractSafeHttpsImageUrl('https://example.com/mods/12345')).toBeNull();
    expect(extractSafeHttpsImageUrl('not a url')).toBeNull();
  });
});
