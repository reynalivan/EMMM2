import { describe, expect, it } from 'vitest';
import type {
  GlossyActiveState,
  GlossyTargetEntry,
  RecolorParams,
} from '@/shared/api/tauri/bindings.gen';
import {
  findEntryForPickedHit,
  formatActiveStudioParts,
  formatSkinSummary,
  formatStudioSummary,
  getActiveRecolorLayers,
  hasActiveBodyShapeParams,
  isHairEntryPath,
  isModStudioSupportedGameType,
  normalizeOutfit,
} from './studioDomain';

const tMock = (key: string, params?: Record<string, unknown>) =>
  params ? `${key}:${JSON.stringify(params)}` : key;

describe('studioDomain', () => {
  describe('isModStudioSupportedGameType', () => {
    it('supports GIMI (0), SRMI (1), ZZMI (3), EFMI (4), and HIMI (5)', () => {
      expect(isModStudioSupportedGameType(0)).toBe(true);
      expect(isModStudioSupportedGameType(1)).toBe(true);
      expect(isModStudioSupportedGameType(3)).toBe(true);
      expect(isModStudioSupportedGameType(4)).toBe(true);
      expect(isModStudioSupportedGameType(5)).toBe(true);
    });

    it('rejects WWMI (2), unknown ids, null, and undefined', () => {
      expect(isModStudioSupportedGameType(2)).toBe(false);
      expect(isModStudioSupportedGameType(99)).toBe(false);
      expect(isModStudioSupportedGameType(null)).toBe(false);
      expect(isModStudioSupportedGameType(undefined)).toBe(false);
    });
  });

  describe('getActiveRecolorLayers', () => {
    const hairLayer: RecolorParams = {
      target: 'hair',
      preset: 'sakura',
      target_hex: '#f49cb8',
      strength: 85,
    };
    const offLayer: RecolorParams = {
      target: 'off',
      preset: 'blue',
      target_hex: '#3b82f6',
      strength: 85,
    };
    const zeroStrengthLayer: RecolorParams = {
      target: 'outfit',
      preset: 'ink',
      target_hex: '#2c2c32',
      strength: 0,
    };
    const excludeUvLayer: RecolorParams = {
      target: 'custom_uv',
      preset: 'custom',
      target_hex: '#a855f7',
      strength: 0,
      exclude_mode: true,
    };

    it('prefers non-empty recolorLayers and filters out off/zero-strength layers', () => {
      expect(
        getActiveRecolorLayers([offLayer, hairLayer, zeroStrengthLayer, excludeUvLayer], offLayer),
      ).toEqual([hairLayer, excludeUvLayer]);
    });

    it('falls back to legacy single recolor when recolorLayers is empty', () => {
      expect(getActiveRecolorLayers([], hairLayer)).toEqual([hairLayer]);
      expect(getActiveRecolorLayers(undefined, hairLayer)).toEqual([hairLayer]);
      expect(getActiveRecolorLayers([], offLayer)).toEqual([]);
      expect(getActiveRecolorLayers([], zeroStrengthLayer)).toEqual([]);
    });
  });

  describe('isHairEntryPath', () => {
    it('matches hair tokens and treats Head as hair on GIMI/EFMI/HIMI but not SRMI/ZZMI', () => {
      expect(isHairEntryPath('Mods/AmberHairLightMap.dds', 0)).toBe(true);
      expect(isHairEntryPath('Mods/AmberHeadLightMap.dds', 0)).toBe(true);
      expect(isHairEntryPath('Mods/EndfieldHeadLightMap.dds', 4)).toBe(true);
      expect(isHairEntryPath('Mods/KafkaHeadLightMap.dds', 1)).toBe(false);
      expect(isHairEntryPath('Mods/EllenHeadMaterialMap.dds', 3)).toBe(false);
      expect(isHairEntryPath('Mods/AmberFaceDiffuse.dds', 0)).toBe(false);
      expect(isHairEntryPath('Mods/AmberHeadlessBody.dds', 0)).toBe(false);
    });
  });

  describe('hasActiveBodyShapeParams', () => {
    it('detects geometry deltas and chest_jiggle > 0', () => {
      expect(hasActiveBodyShapeParams(null)).toBe(false);
      expect(
        hasActiveBodyShapeParams({
          chest: 0,
          waist_belly: 0,
          hips: 0,
          thighs: 0,
          chest_jiggle: 0,
        }),
      ).toBe(false);
      expect(
        hasActiveBodyShapeParams({
          chest: 0,
          waist_belly: 0,
          hips: 0,
          thighs: 0,
          chest_jiggle: 35,
        }),
      ).toBe(true);
      expect(
        hasActiveBodyShapeParams({
          chest: 0,
          waist_belly: -10,
          hips: 0,
          thighs: 0,
          chest_jiggle: 0,
        }),
      ).toBe(true);
    });
  });

  describe('normalizeOutfit', () => {
    it('maps legacy stocking_sheen outfit finish into sheer percentage', () => {
      expect(normalizeOutfit('stocking_sheen', 0)).toEqual({
        outfitFinish: 'off',
        stockingSheer: 55,
      });
      expect(normalizeOutfit('stocking_sheen', 70)).toEqual({
        outfitFinish: 'off',
        stockingSheer: 70,
      });
      expect(normalizeOutfit('latex', 30)).toEqual({
        outfitFinish: 'latex',
        stockingSheer: 30,
      });
    });
  });

  describe('findEntryForPickedHit', () => {
    const entries: GlossyTargetEntry[] = [
      {
        rel_path: 'Body/AmberBodyLightMap.dds',
        target_kind: 'gimi_light_map',
        paired_diffuse_rel_path: 'Body/AmberBodyDiffuse.dds',
        width: 2048,
        height: 2048,
        skin_coverage_pct: 35,
        has_backup: false,
        recommended: true,
        mask_preview_data_url: null,
      },
    ];

    it('matches by lightMapRelPath or paired_diffuse_rel_path fallback', () => {
      expect(
        findEntryForPickedHit(entries, {
          lightMapRelPath: null,
          diffuseRelPath: '.\\Body\\AmberBodyDiffuse.dds',
        })?.rel_path,
      ).toBe('Body/AmberBodyLightMap.dds');

      expect(
        findEntryForPickedHit(entries, {
          lightMapRelPath: 'AmberBodyLightMap.dds',
          diffuseRelPath: null,
        })?.rel_path,
      ).toBe('Body/AmberBodyLightMap.dds');
    });
  });

  describe('formatActiveStudioParts & formatStudioSummary', () => {
    it('includes recolor_layers, stocking_sheer, and skin_highlight_intensity in active parts', () => {
      const state: GlossyActiveState = {
        preset: 'none',
        grainy: false,
        red_intensity: 0,
        blue_sharpness: 0,
        skin_highlight_intensity: 65,
        stocking_sheer: 55,
        recolor: { target: 'off', preset: 'blue', target_hex: '#3b82f6', strength: 0 },
        recolor_layers: [{ target: 'hair', preset: 'sakura', target_hex: '#f49cb8', strength: 85 }],
      };

      const parts = formatActiveStudioParts(state, true, tMock);
      expect(parts).toEqual([
        'glossy_skin.highlight_badge:{"pct":65}',
        'glossy_skin.stocking_badge:{"pct":55}',
        'glossy_skin.recolor_badge',
        'glossy_skin.tab_body_shape',
      ]);
    });

    it('formats unified localized studio summary and skin summary', () => {
      const summary = formatStudioSummary(
        {
          level: 'custom',
          skinTanAmount: 40,
          wetPreset: 'sweaty',
          outfitFinish: 'latex',
          stockingSheer: 60,
          recolorLayers: [
            { target: 'hair', preset: 'sakura', target_hex: '#f49cb8', strength: 85 },
            { target: 'outfit', preset: 'ink', target_hex: '#2c2c32', strength: 90 },
          ],
          hasBodyShape: true,
        },
        tMock,
      );
      expect(summary).toContain('glossy_skin.summary_custom');
      expect(summary).toContain('glossy_skin.summary_tan:{"value":"+40"}');
      expect(summary).toContain('glossy_skin.summary_wet');
      expect(summary).toContain('glossy_skin.outfit_latex');
      expect(summary).toContain('glossy_skin.stocking_badge:{"pct":60}');
      expect(summary).toContain('glossy_skin.summary_colors:{"count":2}');
      expect(summary).toContain('glossy_skin.summary_body');

      expect(formatSkinSummary('level_3', -20, tMock)).toBe(
        'Lv 3 · glossy_skin.summary_tan:{"value":"-20"}',
      );
      expect(formatSkinSummary('none', 0, tMock)).toBeNull();
    });
  });
});
