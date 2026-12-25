import { describe, expect, it } from 'vitest';
import type { ObjectSummary } from '@/entities/game-object';
import { recommendTargetObject, resolveTargetRecommendation } from './recommendTargetObject';

const makeObj = (id: string, name: string, object_type: string = 'Character'): ObjectSummary => ({
  id,
  name,
  object_type,
  folder_path: `E:/Mods/${name}`,
  matched_entry_key: null,
  matched_alias_name: null,
  matched_confidence: null,
  matched_reason: null,
  matched_source: null,
  randomizer_mode: null,
  sub_category: null,
  status: 1,
  metadata: '',
  tags: '',
  hash_db: null,
  custom_skins: null,
  is_pinned: false,
  is_auto_sync: false,
  thumbnail_path: null,
  created_at: null,
  mod_count: 1,
  enabled_count: 0,
  safe_mod_count: 1,
  unsafe_mod_count: 0,
  unclassified_mod_count: 0,
  available_update_count: 0,
  is_object_disabled: false,
  has_naming_conflict: false,
  active_mod_paths: null,
});

describe('recommendTargetObject', () => {
  const objects = [
    makeObj('obj-aino', 'Aino'),
    makeObj('obj-raiden', 'Raiden Shogun'),
    makeObj('obj-raiden-short', 'Raiden'),
    makeObj('obj-ayaka', 'Kamisato Ayaka'),
    makeObj('obj-ai', 'Ai'),
  ];

  it('prefers exact subcategory match', () => {
    const match = recommendTargetObject(
      {
        name: 'Pochacco Outfit',
        category_name: 'Skins',
        subcategory_name: 'Aino',
        mapped_category: 'Character',
      },
      objects,
    );
    expect(match?.id).toBe('obj-aino');
  });

  it('matches object name in mod title without false substring hits', () => {
    const match = recommendTargetObject(
      {
        name: 'Main Menu Texture Overhaul',
        category_name: 'UI',
        mapped_category: 'UI',
      },
      objects,
    );
    expect(match).toBeNull();

    const ainoMatch = recommendTargetObject(
      {
        name: 'AinoMod Pochacco 4e969',
        category_name: 'Skins',
        mapped_category: 'Character',
      },
      objects,
    );
    expect(ainoMatch?.id).toBe('obj-aino');
  });

  it('breaks ties by longest specific name', () => {
    const match = recommendTargetObject(
      {
        name: 'Raiden Shogun Electro Glow',
        category_name: 'Skins',
        mapped_category: 'Character',
      },
      objects,
    );
    expect(match?.id).toBe('obj-raiden');
  });

  it('returns null when nothing matches confidently', () => {
    const match = recommendTargetObject(
      {
        name: 'Cool Shader Pack',
        category_name: 'Other/Misc',
        mapped_category: 'Other',
      },
      objects,
    );
    expect(match).toBeNull();
  });

  it('detects target object from archive ZIP preview entries with CamelCase splitting', () => {
    const match = resolveTargetRecommendation(
      {
        name: 'Pochacco Outfit',
        category_name: 'Skins',
        mapped_category: 'Character',
        archive_entries: ['AinoMod pochacco/AinoBodyADiffuse.png', 'AinoMod pochacco/merged.ini'],
      },
      objects,
    );
    expect(match?.kind).toBe('object');
    expect(match?.object?.id).toBe('obj-aino');
    expect(match?.source).toBe('archive');
  });

  it('uses description HTML as secondary signal when title and archive are generic', () => {
    const match = resolveTargetRecommendation(
      {
        name: 'Spring Special Pack',
        category_name: 'Skins',
        mapped_category: 'Character',
        description_html: '<p>Custom dress made for <strong>Kamisato Ayaka</strong>.</p>',
      },
      objects,
    );
    expect(match?.kind).toBe('object');
    expect(match?.object?.id).toBe('obj-ayaka');
    expect(match?.source).toBe('description');
  });

  it('falls back to canonical catalog aliases when object is not yet in local library', () => {
    const match = resolveTargetRecommendation(
      {
        name: 'Summer Breeze Mod',
        category_name: 'Skins',
        subcategory_name: 'Furina',
        mapped_category: 'Character',
      },
      objects,
      [
        {
          entryKey: 'char:furina',
          name: 'Furina',
          category: 'Character',
          metadata: {},
          thumbnailPath: null,
          aliases: ['Focalors'],
        },
      ],
    );
    expect(match?.kind).toBe('catalog');
    expect(match?.catalogEntry?.entryKey).toBe('char:furina');
    expect(match?.source).toBe('subcategory');
  });
});
