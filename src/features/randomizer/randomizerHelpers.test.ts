import { describe, expect, it } from 'vitest';
import {
  buildBackupCollectionName,
  buildRandomizerRefreshDescriptor,
  categoryLabel,
  defaultScope,
} from './randomizerHelpers';

describe('randomizerHelpers', () => {
  it('returns expected default scope and translated category labels', () => {
    expect(defaultScope()).toEqual({ categories: ['Character'], include_unclassified: false });
    const t = (key: string) => key;
    expect(categoryLabel('Character', t)).toBe('randomizer.scope_character');
    expect(categoryLabel('Weapon', t)).toBe('randomizer.scope_weapon');
    expect(categoryLabel('UI', t)).toBe('randomizer.scope_ui');
    expect(categoryLabel('Other', t)).toBe('randomizer.scope_other');
    expect(categoryLabel(null, t)).toBe('randomizer.scope_unclassified');
  });

  it('formats backup collection name with timestamp prefix', () => {
    expect(buildBackupCollectionName()).toMatch(
      /^Backup before shuffle \d{4}-\d{2}-\d{2} \d{2}:\d{2}$/,
    );
  });

  it('uses explicit refresh scopes when present and falls back to default mutation scopes', () => {
    const withScopes = buildRandomizerRefreshDescriptor({
      refresh_scopes: ['mods'],
    } as unknown as Parameters<typeof buildRandomizerRefreshDescriptor>[0]);
    const fallback = buildRandomizerRefreshDescriptor({
      refresh_scopes: [],
    } as unknown as Parameters<typeof buildRandomizerRefreshDescriptor>[0]);

    expect(withScopes).toBeDefined();
    expect(fallback).toBeDefined();
    expect(withScopes).not.toEqual(fallback);
  });
});
