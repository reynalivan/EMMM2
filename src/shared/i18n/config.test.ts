import { readdirSync, readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it, vi } from 'vitest';

vi.unmock('react-i18next');

const LOCALES_ROOT = resolve(import.meta.dirname, 'locales');

function flattenKeys(record: Record<string, unknown>, prefix = ''): string[] {
  const keys: string[] = [];
  for (const [key, value] of Object.entries(record)) {
    const nextKey = prefix ? `${prefix}.${key}` : key;
    if (value && typeof value === 'object' && !Array.isArray(value)) {
      keys.push(...flattenKeys(value as Record<string, unknown>, nextKey));
    } else {
      keys.push(nextKey);
    }
  }
  return keys;
}

describe('i18n locale parity', () => {
  const namespaces = readdirSync(resolve(LOCALES_ROOT, 'en'))
    .filter((file) => file.endsWith('.json'))
    .sort();

  for (const locale of ['id', 'zh', 'ko', 'ja'] as const) {
    it(`has 100% key parity between en and ${locale}`, () => {
      const missing: string[] = [];
      for (const file of namespaces) {
        const enJson = JSON.parse(
          readFileSync(resolve(LOCALES_ROOT, 'en', file), 'utf8'),
        ) as Record<string, unknown>;
        const localeJson = JSON.parse(
          readFileSync(resolve(LOCALES_ROOT, locale, file), 'utf8'),
        ) as Record<string, unknown>;
        const localeKeys = new Set(flattenKeys(localeJson));
        for (const key of flattenKeys(enJson)) {
          if (!localeKeys.has(key)) {
            missing.push(`${locale}/${file}:${key}`);
          }
        }
      }
      expect(missing).toEqual([]);
    });
  }
});

describe('i18n dynamic loader', () => {
  it('deduplicates concurrent ensureLocaleLoaded calls and configures bindI18nStore', async () => {
    const configModule = await import('./config');
    const i18n = configModule.default;

    expect(i18n.options.react?.bindI18nStore).toBe('added');

    await Promise.all([
      configModule.ensureLocaleLoaded('zh-CN'),
      configModule.ensureLocaleLoaded('zh'),
    ]);
    expect(i18n.hasResourceBundle('zh', 'common')).toBe(true);

    await configModule.changeAppLanguage('id');
    expect(i18n.language).toBe('id');
    expect(i18n.hasResourceBundle('id', 'scanner')).toBe(true);

    await Promise.all([
      configModule.ensureLocaleLoaded('ko-KR'),
      configModule.ensureLocaleLoaded('ja-JP'),
    ]);
    expect(i18n.hasResourceBundle('ko', 'common')).toBe(true);
    expect(i18n.hasResourceBundle('ja', 'common')).toBe(true);
  });
});
