import { describe, expect, it } from 'vitest';
import type { ActiveKeyBinding } from '@/shared/api/tauri/bindings.gen';
import {
  findConflictingKeys,
  findSharedKeys,
  formatCompactValueSummary,
  formatControlSectionLabel,
  getBindingConflictCount,
  getBindingTargetScope,
  getFieldShareSummary,
  hasSameScopeSharedBinding,
  hasSharedBinding,
  matchesBindingQuery,
  normalizeKeySignature,
} from './keybindingDisplay';

function makeBinding(overrides: Partial<ActiveKeyBinding>): ActiveKeyBinding {
  return {
    mod_name: 'Ayaka Dress',
    folder_path: 'E:/Mods/AyakaDress',
    object_type: 'Character',
    matched_alias_name: 'Ayaka',
    section_name: 'KeySwap_Coat',
    key: 'K',
    back: null,
    control_kind: 'key_toggle',
    value_summary: '0: Default, 1: Coat',
    ...overrides,
  };
}

describe('keybindingDisplay', () => {
  it('cleans 3DMigoto key prefixes into readable labels', () => {
    expect(formatControlSectionLabel('KeySwap_Jacket_01')).toBe('Jacket 01');
    expect(formatControlSectionLabel('KeyToggleHat')).toBe('Hat');
    expect(formatControlSectionLabel('KeyToggle')).toBe('KeyToggle');
  });

  it('normalizes signatures and detects key conflicts across distinct mod folders', () => {
    expect(normalizeKeySignature('ctrl + k')).toBe('CTRL+K');
    const a = makeBinding({ folder_path: 'E:/Mods/ModA', key: 'ctrl + VK_K' });
    const b = makeBinding({ folder_path: 'E:/Mods/ModB', key: 'CTRL+K' });
    const cSameFolder = makeBinding({
      folder_path: 'E:/Mods/ModA',
      section_name: 'KeySwap_Hair',
      key: 'J',
    });

    const conflicts = findConflictingKeys([a, b, cSameFolder]);
    expect(conflicts.get('CTRL+K')).toBe(2);
    expect(conflicts.get('J')).toBeUndefined();
    expect(getBindingConflictCount(a, conflicts)).toBe(2);
    expect(getBindingConflictCount(cSameFolder, conflicts)).toBe(0);
  });

  it('distinguishes cross-target shared keys, same-target shared keys, and generic Other buckets', () => {
    const linnea = makeBinding({
      mod_name: 'Linnea Dress',
      folder_path: 'E:/Mods/Linnea',
      object_type: 'Character',
      matched_alias_name: 'Linnea',
      key: '6',
      back: null,
    });
    const nicole = makeBinding({
      mod_name: 'Nicole Outfit',
      folder_path: 'E:/Mods/Nicole',
      object_type: 'Character',
      matched_alias_name: 'Nicole',
      key: '6',
      back: '7',
    });
    const linneaAlt = makeBinding({
      mod_name: 'Linnea Summer',
      folder_path: 'E:/Mods/LinneaSummer',
      object_type: 'Character',
      matched_alias_name: 'Linnea',
      key: '6',
      back: null,
    });
    const otherA = makeBinding({
      mod_name: 'Other A',
      folder_path: 'E:/Mods/OtherA',
      object_type: 'Other',
      matched_alias_name: null,
      key: '8',
      back: null,
    });
    const otherB = makeBinding({
      mod_name: 'Other B',
      folder_path: 'E:/Mods/OtherB',
      object_type: 'Other',
      matched_alias_name: null,
      key: '8',
      back: null,
    });

    expect(getBindingTargetScope(linnea)).toBe('linnea');
    expect(getBindingTargetScope(otherA)).toBeNull();

    const shared = findSharedKeys([linnea, nicole, linneaAlt, otherA, otherB]);
    const linneaSummary = getFieldShareSummary(linnea, linnea.key, shared);
    const nicoleKeySummary = getFieldShareSummary(nicole, nicole.key, shared);
    const nicoleBackSummary = getFieldShareSummary(nicole, nicole.back, shared);
    const otherSummary = getFieldShareSummary(otherA, otherA.key, shared);

    expect(linneaSummary?.totalMods).toBe(3);
    expect(linneaSummary?.sameScopeMods).toBe(2);
    expect(linneaSummary?.isSameScope).toBe(true);
    expect(linneaSummary?.otherMembers.map((m) => m.modName)).toEqual([
      'Linnea Summer',
      'Nicole Outfit',
    ]);

    expect(nicoleKeySummary?.totalMods).toBe(3);
    expect(nicoleKeySummary?.isSameScope).toBe(false);
    expect(nicoleBackSummary).toBeNull();

    expect(otherSummary?.totalMods).toBe(2);
    expect(otherSummary?.isSameScope).toBe(false);

    expect(hasSharedBinding(linnea, shared)).toBe(true);
    expect(hasSameScopeSharedBinding(linnea, shared)).toBe(true);
    expect(hasSameScopeSharedBinding(nicole, shared)).toBe(false);
    expect(hasSameScopeSharedBinding(otherA, shared)).toBe(false);
  });

  it('compacts sequential numeric cycle summaries while preserving full tooltip text', () => {
    expect(formatCompactValueSummary('0, 1, 2, 3, 4, 5, 6, 7, 8')).toEqual({
      text: '0–8 (9)',
      title: '0, 1, 2, 3, 4, 5, 6, 7, 8',
    });
    expect(formatCompactValueSummary('0, 1')).toEqual({ text: '0, 1', title: '0, 1' });
    expect(formatCompactValueSummary('0: Default, 1: Coat')).toEqual({
      text: '0: Default, 1: Coat',
      title: '0: Default, 1: Coat',
    });
    expect(formatCompactValueSummary(null)).toEqual({ text: '-' });
  });

  it('matches queries against key, back, cleaned label, and cycle summary', () => {
    const binding = makeBinding({ back: 'ALT+J', value_summary: '0: Default, 1: Summer Coat' });
    expect(matchesBindingQuery(binding, 'alt+j')).toBe(true);
    expect(matchesBindingQuery(binding, 'summer coat')).toBe(true);
    expect(matchesBindingQuery(binding, 'coat')).toBe(true);
    expect(matchesBindingQuery(binding, 'nonexistent')).toBe(false);
  });
});
