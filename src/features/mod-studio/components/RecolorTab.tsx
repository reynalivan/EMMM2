import { ImagePlus, Loader2, Plus, RotateCcw, Trash2 } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type {
  RecolorParams,
  RecolorPreset,
  RecolorTarget,
  UvPickResult,
} from '@/shared/api/tauri/bindings.gen';
import {
  HAIR_SHEEN_LIST,
  RECOLOR_BUILTIN_PRESETS,
  type RecolorBuiltinPreset,
} from './studioConstants';
import { getActiveRecolorLayers } from '../lib/studioDomain';

function buildStrandSwatchBackground(sw: RecolorBuiltinPreset): string {
  const bottom = sw.defaultGradMix ? (sw.tipHex ?? sw.hex) : sw.hex;
  return [
    `radial-gradient(ellipse 92% 24% at 50% 34%, ${sw.highlightHex} 0%, transparent 74%)`,
    'repeating-linear-gradient(90deg, transparent 0px, transparent 3px, rgba(255,255,255,0.09) 3px, rgba(255,255,255,0.09) 5px, rgba(0,0,0,0.09) 5px, rgba(0,0,0,0.09) 7px)',
    `linear-gradient(180deg, ${sw.shadowHex} 0%, ${sw.hex} 46%, ${bottom} 100%)`,
  ].join(', ');
}

interface BuiltinPresetGridProps {
  busy: boolean;
  activePreset: RecolorPreset;
  activeHex: string;
  compact?: boolean;
  onSelectPreset: (preset: RecolorBuiltinPreset) => void;
  onSelectCustomHex: (hex: string) => void;
}

function BuiltinPresetGrid({
  busy,
  activePreset,
  activeHex,
  compact = false,
  onSelectPreset,
  onSelectCustomHex,
}: BuiltinPresetGridProps) {
  const { t } = useTranslation('common');
  const activeMeta = RECOLOR_BUILTIN_PRESETS.find((p) => p.id === activePreset) ?? null;

  return (
    <div className="flex flex-col gap-1.5">
      <div className="flex items-center justify-between gap-2">
        <span className="text-[10px] font-semibold opacity-70">
          {t('glossy_skin.recolor_builtin_presets', { count: RECOLOR_BUILTIN_PRESETS.length })}
        </span>
        <label className="btn btn-ghost btn-xs h-6 min-h-6 gap-1 rounded-md border border-base-content/15 px-2 text-[10px]">
          <input
            type="color"
            value={activeHex}
            disabled={busy}
            aria-label={t('glossy_skin.recolor_custom')}
            className="h-3 w-3.5 cursor-pointer border-0 bg-transparent p-0"
            onChange={(e) => onSelectCustomHex(e.target.value)}
          />
          <span>{t('glossy_skin.recolor_custom')}</span>
        </label>
      </div>

      <div className="grid grid-cols-5 gap-1.5">
        {RECOLOR_BUILTIN_PRESETS.map((sw) => {
          const isSelected = activePreset === sw.id;
          const label = t(`glossy_skin.recolor_color_${sw.id}`);
          const desc = t(`glossy_skin.recolor_desc_${sw.id}`);
          return (
            <button
              key={sw.id}
              type="button"
              disabled={busy}
              aria-pressed={isSelected}
              title={`${label} — ${desc}`}
              className={`group flex flex-col overflow-hidden rounded-lg border text-left transition-all focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-secondary ${
                isSelected
                  ? 'border-secondary ring-1 ring-secondary shadow-sm'
                  : 'border-base-content/15 hover:border-secondary/60'
              }`}
              onClick={() => onSelectPreset(sw)}
            >
              <span
                aria-hidden="true"
                className={`block w-full ${compact ? 'h-5' : 'h-7'}`}
                style={{ background: buildStrandSwatchBackground(sw) }}
              />
              <span
                className={`w-full truncate px-1 py-0.5 text-center text-[10px] leading-tight ${
                  isSelected
                    ? 'bg-secondary/15 font-semibold text-base-content'
                    : 'bg-base-200/75 text-base-content/85 group-hover:text-base-content'
                }`}
              >
                {label}
              </span>
            </button>
          );
        })}
      </div>

      {activeMeta && (
        <p className="truncate text-[10px] opacity-70">
          <span className="font-semibold opacity-95">
            {t(`glossy_skin.recolor_color_${activeMeta.id}`)}
          </span>
          {' · '}
          {t(`glossy_skin.recolor_desc_${activeMeta.id}`)}
        </p>
      )}
    </div>
  );
}

interface RecolorTabProps {
  busy: boolean;
  recolor: RecolorParams;
  recolorLayers: RecolorParams[];
  uvTolerance: number;
  uvPickResult: UvPickResult | null;
  hasPairedDiffuse: boolean;
  matchingHairImage?: boolean;
  activeUvLayerIdx?: number;
  onSelectUvLayerIdx?: (idx: number) => void;
  onChangeRecolorLayers: (next: RecolorParams[]) => void;
  onChangeUvTolerance: (value: number) => void;
  onMatchHairFromImage?: () => void;
  onResetTab: () => void;
}

const SINGLE_SLOT_TARGETS: Exclude<RecolorTarget, 'off' | 'custom_uv'>[] = ['hair', 'outfit'];

const DEFAULT_SLOT_HEX: Record<Exclude<RecolorTarget, 'off'>, string> = {
  hair: '#3b82f6',
  outfit: '#1e1b22',
  custom_uv: '#a855f7',
};

export function RecolorTab({
  busy,
  recolor,
  recolorLayers,
  uvTolerance,
  uvPickResult,
  hasPairedDiffuse,
  matchingHairImage = false,
  activeUvLayerIdx = 0,
  onSelectUvLayerIdx,
  onChangeRecolorLayers,
  onChangeUvTolerance,
  onMatchHairFromImage,
  onResetTab,
}: RecolorTabProps) {
  const { t } = useTranslation('common');

  const effectiveBase = (): RecolorParams[] => getActiveRecolorLayers(recolorLayers, recolor);

  const getActiveLayer = (
    target: Exclude<RecolorTarget, 'off' | 'custom_uv'>,
  ): RecolorParams | null =>
    effectiveBase().find((l) => l.target === target && (l.strength ?? 0) > 0) ?? null;

  const uvLayers = effectiveBase()
    .map((layer, rawIdx) => ({ layer, rawIdx }))
    .filter((item) => item.layer.target === 'custom_uv');

  const syncLayers = (updated: RecolorParams[]) => {
    onChangeRecolorLayers(updated);
  };

  const upsertSingleSlot = (
    target: Exclude<RecolorTarget, 'off' | 'custom_uv'>,
    next: RecolorParams | null,
  ) => {
    const filtered = effectiveBase().filter((l) => l.target !== target && l.target !== 'off');
    syncLayers(next ? [...filtered, next] : filtered);
  };

  const addUvLayer = () => {
    const base = effectiveBase().filter((l) => l.target !== 'off');
    const nextIdx = base.filter((l) => l.target === 'custom_uv').length;
    const presetSwatch = RECOLOR_BUILTIN_PRESETS[(nextIdx + 3) % RECOLOR_BUILTIN_PRESETS.length];
    const next: RecolorParams = {
      target: 'custom_uv',
      preset: presetSwatch?.id ?? 'custom',
      target_hex: presetSwatch?.hex ?? DEFAULT_SLOT_HEX.custom_uv,
      strength: 85,
      custom_uv_seed: null,
    };
    syncLayers([...base, next]);
    onSelectUvLayerIdx?.(nextIdx);
  };

  const updateUvLayer = (rawIdx: number, patch: Partial<RecolorParams>) => {
    const base = effectiveBase();
    const updated = base.map((item, idx) => (idx === rawIdx ? { ...item, ...patch } : item));
    syncLayers(updated);
  };

  const removeUvLayer = (rawIdx: number, uvOrderIdx: number) => {
    const base = effectiveBase();
    const updated = base.filter((_, idx) => idx !== rawIdx);
    syncLayers(updated);
    if (activeUvLayerIdx >= uvOrderIdx && activeUvLayerIdx > 0) {
      onSelectUvLayerIdx?.(activeUvLayerIdx - 1);
    }
  };

  const customUvEnabled = uvLayers.length > 0;

  return (
    <div className="flex flex-col gap-3">
      <div className="flex items-center justify-between gap-2">
        <div>
          <span className="text-xs font-semibold opacity-85">
            {t('glossy_skin.recolor_multi_title')}
          </span>
          <p className="text-[11px] opacity-60">{t('glossy_skin.recolor_multi_hint')}</p>
        </div>
        <button
          type="button"
          className="btn btn-ghost btn-xs gap-1 opacity-70 hover:opacity-100"
          disabled={busy}
          title={t('glossy_skin.reset_tab')}
          onClick={onResetTab}
        >
          <RotateCcw size={12} aria-hidden="true" />
          <span>{t('glossy_skin.reset_tab')}</span>
        </button>
      </div>

      {SINGLE_SLOT_TARGETS.map((target) => {
        const active = getActiveLayer(target);
        const enabled = Boolean(active);
        const hex = active?.target_hex ?? DEFAULT_SLOT_HEX[target];
        const strength = active?.strength ?? 85;
        const preset = active?.preset ?? 'custom';
        const isHair = target === 'hair';
        const ombreActive = (active?.gradient_mix ?? 0) > 0;
        const tipHex = active?.tip_hex ?? '#ec4899';
        const gradStart = active?.gradient_start ?? 52;
        const gradFade = active?.gradient_fade ?? 35;
        const gradMix = active?.gradient_mix ?? 0;
        const hairSheen = active?.hair_sheen ?? 'off';
        const strandContrast = active?.strand_contrast ?? 0;
        const strandDepth = active?.strand_depth ?? 0;

        return (
          <div
            key={target}
            className={`flex flex-col gap-2.5 rounded-2xl border p-3.5 transition-colors ${
              enabled
                ? 'border-secondary/40 bg-secondary/5'
                : 'border-base-content/10 bg-base-200/25'
            }`}
          >
            <div className="flex flex-wrap items-center justify-between gap-2">
              <label className="flex cursor-pointer items-center gap-2 text-xs font-semibold">
                <input
                  type="checkbox"
                  className="toggle toggle-secondary toggle-xs"
                  checked={enabled}
                  disabled={busy}
                  aria-label={t(`glossy_skin.recolor_target_${target}`)}
                  onChange={(e) => {
                    if (e.target.checked) {
                      upsertSingleSlot(target, {
                        target,
                        preset: isHair ? 'blue' : 'black',
                        target_hex: DEFAULT_SLOT_HEX[target],
                        strength: 85,
                        custom_uv_seed: null,
                        preserve_metallic: true,
                        exclude_hair_accessories: true,
                        hair_sheen: 'off',
                        strand_contrast: 0,
                        strand_depth: 0,
                        gradient_start: 52,
                        gradient_fade: 35,
                        gradient_mix: 0,
                      });
                    } else {
                      upsertSingleSlot(target, null);
                    }
                  }}
                />
                <span>{t(`glossy_skin.recolor_target_${target}`)}</span>
              </label>
              <div className="flex items-center gap-2">
                {isHair && onMatchHairFromImage && (
                  <button
                    type="button"
                    disabled={busy || matchingHairImage}
                    className="btn btn-outline btn-secondary btn-xs h-6 min-h-6 gap-1 px-2 text-[10px]"
                    onClick={onMatchHairFromImage}
                  >
                    {matchingHairImage ? (
                      <Loader2 size={11} className="animate-spin" aria-hidden="true" />
                    ) : (
                      <ImagePlus size={11} aria-hidden="true" />
                    )}
                    <span>
                      {matchingHairImage
                        ? t('glossy_skin.recolor_hair_matching')
                        : t('glossy_skin.recolor_hair_match_image')}
                    </span>
                  </button>
                )}
                {enabled && (
                  <span className="inline-flex items-center gap-1.5 text-[11px] font-mono">
                    <span
                      aria-hidden="true"
                      className="h-3 w-3 rounded-full border border-black/25"
                      style={{
                        background:
                          isHair && ombreActive
                            ? `linear-gradient(135deg, ${hex} 45%, ${tipHex} 100%)`
                            : hex,
                      }}
                    />
                    {strength}%
                  </span>
                )}
              </div>
            </div>

            {enabled && active && (
              <>
                <BuiltinPresetGrid
                  busy={busy}
                  activePreset={preset}
                  activeHex={hex}
                  onSelectPreset={(sw) => {
                    const hasBuiltinOmbre = Boolean(sw.defaultGradMix && sw.defaultGradMix > 0);
                    const keepExistingOmbre = !hasBuiltinOmbre && (active.gradient_mix ?? 0) > 0;
                    upsertSingleSlot(target, {
                      ...active,
                      preset: sw.id,
                      target_hex: sw.hex,
                      shadow_hex: null,
                      highlight_hex: null,
                      ...(isHair
                        ? {
                            tip_hex: hasBuiltinOmbre
                              ? (sw.tipHex ?? null)
                              : keepExistingOmbre
                                ? (active.tip_hex ?? sw.tipHex ?? tipHex)
                                : (sw.tipHex ?? null),
                            gradient_mix: hasBuiltinOmbre
                              ? (sw.defaultGradMix ?? 0)
                              : keepExistingOmbre
                                ? (active.gradient_mix ?? 0)
                                : 0,
                            strand_contrast: sw.defaultContrast,
                            hair_sheen: sw.defaultSheen,
                          }
                        : {}),
                    });
                  }}
                  onSelectCustomHex={(nextHex) =>
                    upsertSingleSlot(target, {
                      ...active,
                      preset: 'custom',
                      target_hex: nextHex,
                    })
                  }
                />

                <input
                  type="range"
                  min={10}
                  max={100}
                  step={5}
                  value={strength}
                  disabled={busy}
                  aria-label={`${t(`glossy_skin.recolor_target_${target}`)} ${t('glossy_skin.recolor_strength')}`}
                  className="range range-secondary range-xs w-full"
                  onChange={(e) =>
                    upsertSingleSlot(target, { ...active, strength: Number(e.target.value) })
                  }
                />

                {isHair && (
                  <div className="flex flex-col gap-2.5 border-t border-base-content/10 pt-2.5">
                    {/* Hair Sheen LightMap finish */}
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <span className="text-[11px] font-medium opacity-75">
                        {t('glossy_skin.recolor_hair_sheen')}
                      </span>
                      <div className="inline-flex items-center gap-0.5 rounded-lg bg-base-300/60 p-0.5">
                        {HAIR_SHEEN_LIST.map((sh) => (
                          <button
                            key={sh}
                            type="button"
                            disabled={busy}
                            className={`btn btn-xs h-6 min-h-6 px-2 text-[10px] ${
                              hairSheen === sh ? 'btn-secondary shadow-sm' : 'btn-ghost'
                            }`}
                            onClick={() => upsertSingleSlot(target, { ...active, hair_sheen: sh })}
                          >
                            {t(`glossy_skin.recolor_hair_sheen_${sh}`)}
                          </button>
                        ))}
                      </div>
                    </div>

                    {/* Strand Contrast */}
                    <label className="flex items-center gap-2 text-[11px]">
                      <span className="w-24 shrink-0 opacity-70">
                        {t('glossy_skin.recolor_hair_strand_contrast')}
                      </span>
                      <input
                        type="range"
                        min={-30}
                        max={50}
                        step={5}
                        value={strandContrast}
                        disabled={busy}
                        aria-label={t('glossy_skin.recolor_hair_strand_contrast')}
                        className="range range-secondary range-xs flex-1"
                        onDoubleClick={() =>
                          upsertSingleSlot(target, { ...active, strand_contrast: 0 })
                        }
                        onChange={(e) =>
                          upsertSingleSlot(target, {
                            ...active,
                            strand_contrast: Number(e.target.value),
                          })
                        }
                      />
                      <span className="w-9 text-right font-mono text-[10px]">
                        {strandContrast > 0 ? `+${strandContrast}` : strandContrast}
                      </span>
                    </label>

                    {/* Per-Lock Strand Depth */}
                    <label className="flex items-center gap-2 text-[11px]">
                      <span className="w-24 shrink-0 opacity-70">
                        {t('glossy_skin.recolor_hair_strand_depth')}
                      </span>
                      <input
                        type="range"
                        min={0}
                        max={100}
                        step={5}
                        value={strandDepth}
                        disabled={busy}
                        aria-label={t('glossy_skin.recolor_hair_strand_depth')}
                        className="range range-secondary range-xs flex-1"
                        onDoubleClick={() =>
                          upsertSingleSlot(target, { ...active, strand_depth: 0 })
                        }
                        onChange={(e) =>
                          upsertSingleSlot(target, {
                            ...active,
                            strand_depth: Number(e.target.value),
                          })
                        }
                      />
                      <span className="w-9 text-right font-mono text-[10px]">{strandDepth}%</span>
                    </label>

                    {/* Root-to-Tip Ombre / Dip-Dye */}
                    <div className="flex flex-col gap-2 rounded-xl border border-base-content/10 bg-base-100/40 p-2.5">
                      <div className="flex items-center justify-between gap-2">
                        <label className="flex cursor-pointer items-center gap-2 text-[11px] font-medium">
                          <input
                            type="checkbox"
                            className="toggle toggle-secondary toggle-xs"
                            checked={ombreActive}
                            disabled={busy}
                            aria-label={t('glossy_skin.recolor_hair_ombre')}
                            onChange={(e) =>
                              upsertSingleSlot(target, {
                                ...active,
                                tip_hex: active.tip_hex ?? tipHex,
                                gradient_start: e.target.checked
                                  ? ombreActive
                                    ? gradStart
                                    : 42
                                  : gradStart,
                                gradient_fade: e.target.checked
                                  ? ombreActive
                                    ? gradFade
                                    : 32
                                  : gradFade,
                                gradient_mix: e.target.checked ? Math.max(80, gradMix) : 0,
                              })
                            }
                          />
                          <span>{t('glossy_skin.recolor_hair_ombre')}</span>
                        </label>
                        {ombreActive && (
                          <label className="inline-flex cursor-pointer items-center gap-1.5 text-[10px]">
                            <span className="opacity-70">
                              {t('glossy_skin.recolor_hair_tip_color')}
                            </span>
                            <input
                              type="color"
                              value={tipHex}
                              disabled={busy}
                              aria-label={t('glossy_skin.recolor_hair_tip_color')}
                              className="h-5 w-6 cursor-pointer rounded border border-base-content/15 bg-transparent p-0"
                              onChange={(e) =>
                                upsertSingleSlot(target, { ...active, tip_hex: e.target.value })
                              }
                            />
                          </label>
                        )}
                      </div>
                      {ombreActive && (
                        <div className="grid grid-cols-3 gap-2 pt-0.5 text-[10px]">
                          <label className="flex flex-col gap-1">
                            <div className="flex justify-between opacity-75">
                              <span>{t('glossy_skin.recolor_hair_grad_start')}</span>
                              <span className="font-mono">{gradStart}%</span>
                            </div>
                            <input
                              type="range"
                              min={10}
                              max={90}
                              step={5}
                              value={gradStart}
                              disabled={busy}
                              className="range range-secondary range-xs w-full"
                              onChange={(e) =>
                                upsertSingleSlot(target, {
                                  ...active,
                                  gradient_start: Number(e.target.value),
                                })
                              }
                            />
                          </label>
                          <label className="flex flex-col gap-1">
                            <div className="flex justify-between opacity-75">
                              <span>{t('glossy_skin.recolor_hair_grad_fade')}</span>
                              <span className="font-mono">{gradFade}%</span>
                            </div>
                            <input
                              type="range"
                              min={10}
                              max={80}
                              step={5}
                              value={gradFade}
                              disabled={busy}
                              className="range range-secondary range-xs w-full"
                              onChange={(e) =>
                                upsertSingleSlot(target, {
                                  ...active,
                                  gradient_fade: Number(e.target.value),
                                })
                              }
                            />
                          </label>
                          <label className="flex flex-col gap-1">
                            <div className="flex justify-between opacity-75">
                              <span>{t('glossy_skin.recolor_hair_grad_mix')}</span>
                              <span className="font-mono">{gradMix}%</span>
                            </div>
                            <input
                              type="range"
                              min={10}
                              max={100}
                              step={5}
                              value={gradMix}
                              disabled={busy}
                              className="range range-secondary range-xs w-full"
                              onChange={(e) =>
                                upsertSingleSlot(target, {
                                  ...active,
                                  gradient_mix: Number(e.target.value),
                                })
                              }
                            />
                          </label>
                        </div>
                      )}
                    </div>

                    {/* Optional Shadow / Highlight Tonal Stop Overrides */}
                    <details className="rounded-xl border border-base-content/10 bg-base-100/35 px-2.5 py-1.5">
                      <summary className="cursor-pointer select-none text-[10px] font-medium opacity-70 hover:opacity-100">
                        {t('glossy_skin.recolor_hair_tonal_stops')}
                      </summary>
                      <div className="flex flex-wrap items-center gap-3 pt-2 pb-1 text-[10px]">
                        <label className="inline-flex cursor-pointer items-center gap-1.5">
                          <span className="opacity-75">
                            {t('glossy_skin.recolor_hair_shadow_color')}
                          </span>
                          <input
                            type="color"
                            value={active.shadow_hex ?? '#241c38'}
                            disabled={busy}
                            aria-label={t('glossy_skin.recolor_hair_shadow_color')}
                            className="h-5 w-6 cursor-pointer rounded border border-base-content/15 bg-transparent p-0"
                            onChange={(e) =>
                              upsertSingleSlot(target, { ...active, shadow_hex: e.target.value })
                            }
                          />
                        </label>
                        <label className="inline-flex cursor-pointer items-center gap-1.5">
                          <span className="opacity-75">
                            {t('glossy_skin.recolor_hair_highlight_color')}
                          </span>
                          <input
                            type="color"
                            value={active.highlight_hex ?? '#fff4e6'}
                            disabled={busy}
                            aria-label={t('glossy_skin.recolor_hair_highlight_color')}
                            className="h-5 w-6 cursor-pointer rounded border border-base-content/15 bg-transparent p-0"
                            onChange={(e) =>
                              upsertSingleSlot(target, { ...active, highlight_hex: e.target.value })
                            }
                          />
                        </label>
                      </div>
                    </details>

                    {/* Auto-Exclude Accessories & Preserve Metal */}
                    <div className="flex flex-wrap items-center gap-x-4 gap-y-1.5 text-[11px]">
                      <label className="flex cursor-pointer items-center gap-2">
                        <input
                          type="checkbox"
                          className="checkbox checkbox-secondary checkbox-xs"
                          checked={active.exclude_hair_accessories !== false}
                          disabled={busy}
                          onChange={(e) =>
                            upsertSingleSlot(target, {
                              ...active,
                              exclude_hair_accessories: e.target.checked,
                            })
                          }
                        />
                        <span className="opacity-80">
                          {t('glossy_skin.recolor_hair_exclude_accessories')}
                        </span>
                      </label>
                      <label className="flex cursor-pointer items-center gap-2">
                        <input
                          type="checkbox"
                          className="checkbox checkbox-secondary checkbox-xs"
                          checked={active.preserve_metallic !== false}
                          disabled={busy}
                          onChange={(e) =>
                            upsertSingleSlot(target, {
                              ...active,
                              preserve_metallic: e.target.checked,
                            })
                          }
                        />
                        <span className="opacity-80">
                          {t('glossy_skin.recolor_preserve_metal')}
                        </span>
                      </label>
                    </div>
                  </div>
                )}

                {target === 'outfit' && (
                  <label className="flex cursor-pointer items-center gap-2 pt-0.5 text-[11px]">
                    <input
                      type="checkbox"
                      className="checkbox checkbox-secondary checkbox-xs"
                      checked={active.preserve_metallic !== false}
                      disabled={busy}
                      onChange={(e) =>
                        upsertSingleSlot(target, {
                          ...active,
                          preserve_metallic: e.target.checked,
                        })
                      }
                    />
                    <span className="opacity-80">{t('glossy_skin.recolor_preserve_metal')}</span>
                  </label>
                )}
              </>
            )}
          </div>
        );
      })}

      {/* Multi-Layer Custom UV Section */}
      <div
        className={`flex flex-col gap-2.5 rounded-2xl border p-3.5 transition-colors ${
          customUvEnabled
            ? 'border-secondary/40 bg-secondary/5'
            : 'border-base-content/10 bg-base-200/25'
        }`}
      >
        <div className="flex items-center justify-between gap-2">
          <label className="flex cursor-pointer items-center gap-2 text-xs font-semibold">
            <input
              type="checkbox"
              className="toggle toggle-secondary toggle-xs"
              checked={customUvEnabled}
              disabled={busy}
              aria-label={t('glossy_skin.recolor_target_custom_uv')}
              onChange={(e) => {
                if (e.target.checked) {
                  addUvLayer();
                } else {
                  syncLayers(effectiveBase().filter((l) => l.target !== 'custom_uv'));
                  onSelectUvLayerIdx?.(0);
                }
              }}
            />
            <span>{t('glossy_skin.recolor_target_custom_uv')}</span>
          </label>
          {customUvEnabled && (
            <button
              type="button"
              disabled={busy}
              className="btn btn-outline btn-secondary btn-xs h-6 min-h-6 gap-1 px-2 text-[10px]"
              onClick={addUvLayer}
            >
              <Plus size={11} aria-hidden="true" />
              {t('glossy_skin.recolor_add_uv_layer')}
            </button>
          )}
        </div>

        {customUvEnabled && (
          <div className="flex flex-col gap-2.5">
            {uvLayers.map(({ layer, rawIdx }, uvIdx) => {
              const isPickedTarget = activeUvLayerIdx === uvIdx;
              const layerHasSeed = Boolean(layer.custom_uv_seed);
              return (
                <div
                  key={`uv-layer-${rawIdx}`}
                  className={`flex flex-col gap-2 rounded-xl border p-2.5 transition-colors ${
                    isPickedTarget
                      ? 'border-info/55 bg-base-100/80 ring-1 ring-info/30'
                      : 'border-base-content/10 bg-base-100/45'
                  }`}
                >
                  <div className="flex items-center justify-between gap-2">
                    <button
                      type="button"
                      className="inline-flex min-w-0 items-center gap-1.5 text-left text-[11px] font-semibold"
                      onClick={() => onSelectUvLayerIdx?.(uvIdx)}
                    >
                      <span
                        aria-hidden="true"
                        className="h-3 w-3 shrink-0 rounded-full border border-black/25"
                        style={{ backgroundColor: layer.target_hex }}
                      />
                      <span className="truncate">
                        {t('glossy_skin.recolor_uv_layer_label', { index: uvIdx + 1 })}
                      </span>
                      {isPickedTarget && (
                        <span className="badge badge-info badge-xs">
                          {t('glossy_skin.recolor_uv_pick_active')}
                        </span>
                      )}
                    </button>
                    <div className="flex shrink-0 items-center gap-1">
                      <span className="font-mono text-[10px] opacity-70">{layer.strength}%</span>
                      <button
                        type="button"
                        disabled={busy}
                        aria-label={t('actions.delete')}
                        className="btn btn-ghost btn-xs h-5 min-h-5 w-5 px-0 text-error/80 hover:text-error"
                        onClick={() => removeUvLayer(rawIdx, uvIdx)}
                      >
                        <Trash2 size={11} aria-hidden="true" />
                      </button>
                    </div>
                  </div>

                  <label className="flex cursor-pointer items-center gap-2 text-[10px]">
                    <input
                      type="checkbox"
                      className="checkbox checkbox-warning checkbox-xs"
                      checked={Boolean(layer.exclude_mode)}
                      disabled={busy}
                      onChange={(e) => updateUvLayer(rawIdx, { exclude_mode: e.target.checked })}
                    />
                    <span className="opacity-80">{t('glossy_skin.recolor_exclude_mode')}</span>
                  </label>

                  {!layer.exclude_mode && (
                    <>
                      <BuiltinPresetGrid
                        busy={busy}
                        compact
                        activePreset={layer.preset}
                        activeHex={layer.target_hex}
                        onSelectPreset={(sw) =>
                          updateUvLayer(rawIdx, {
                            preset: sw.id,
                            target_hex: sw.hex,
                            shadow_hex: null,
                            highlight_hex: null,
                          })
                        }
                        onSelectCustomHex={(nextHex) =>
                          updateUvLayer(rawIdx, {
                            preset: 'custom',
                            target_hex: nextHex,
                          })
                        }
                      />

                      <input
                        type="range"
                        min={10}
                        max={100}
                        step={5}
                        value={layer.strength}
                        disabled={busy}
                        className="range range-secondary range-xs w-full"
                        onChange={(e) =>
                          updateUvLayer(rawIdx, { strength: Number(e.target.value) })
                        }
                      />
                    </>
                  )}

                  <span className={`text-[10px] ${layerHasSeed ? 'opacity-65' : 'text-warning'}`}>
                    {layerHasSeed
                      ? t('glossy_skin.recolor_pick_3d_hint')
                      : t('glossy_skin.uv_pick_required')}
                  </span>
                </div>
              );
            })}

            <div className="flex flex-col gap-1.5 rounded-xl bg-base-300/35 px-2.5 py-2 text-[11px]">
              <div className="flex items-center justify-between gap-2">
                {!hasPairedDiffuse && (
                  <p className="text-[10px] text-warning/85">
                    {t('glossy_skin.uv_pick_no_diffuse_warning')}
                  </p>
                )}
                {uvPickResult && (
                  <span className="badge badge-info badge-xs gap-1 font-mono">
                    <span
                      aria-hidden="true"
                      className="h-2 w-2 rounded-full"
                      style={{ backgroundColor: uvPickResult.swatch_hex }}
                    />
                    {uvPickResult.coverage_pct.toFixed(1)}%
                  </span>
                )}
              </div>
              <label className="flex items-center gap-2 text-[10px]">
                <span className="opacity-65">{t('glossy_skin.uv_tolerance')}</span>
                <input
                  type="range"
                  min={0.04}
                  max={0.32}
                  step={0.02}
                  value={uvTolerance}
                  disabled={busy}
                  className="range range-info range-xs flex-1"
                  onChange={(e) => onChangeUvTolerance(Number(e.target.value))}
                />
                <span className="w-8 text-right font-mono">{uvTolerance.toFixed(2)}</span>
              </label>
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
