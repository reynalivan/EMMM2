import { Plus, RotateCcw, Trash2 } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { RecolorParams, RecolorTarget, UvPickResult } from '@/shared/api/tauri/bindings.gen';
import { RECOLOR_SWATCHES } from './studioConstants';

interface RecolorTabProps {
  busy: boolean;
  recolor: RecolorParams;
  recolorLayers: RecolorParams[];
  uvTolerance: number;
  uvPickResult: UvPickResult | null;
  hasCustomUvSeed: boolean;
  hasPairedDiffuse: boolean;
  activeUvLayerIdx?: number;
  onSelectUvLayerIdx?: (idx: number) => void;
  onChangeRecolor: (updater: (prev: RecolorParams) => RecolorParams) => void;
  onChangeRecolorLayers: (next: RecolorParams[]) => void;
  onChangeUvTolerance: (value: number) => void;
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
  hasCustomUvSeed,
  hasPairedDiffuse,
  activeUvLayerIdx = 0,
  onSelectUvLayerIdx,
  onChangeRecolor,
  onChangeRecolorLayers,
  onChangeUvTolerance,
  onResetTab,
}: RecolorTabProps) {
  const { t } = useTranslation('common');

  const effectiveBase = (): RecolorParams[] =>
    recolorLayers.length > 0
      ? recolorLayers
      : recolor.target !== 'off' && (recolor.strength ?? 0) > 0
        ? [recolor]
        : [];

  const getActiveLayer = (
    target: Exclude<RecolorTarget, 'off' | 'custom_uv'>,
  ): RecolorParams | null => {
    const fromLayers = recolorLayers.find((l) => l.target === target && (l.strength ?? 0) > 0);
    if (fromLayers) return fromLayers;
    if (recolorLayers.length === 0 && recolor.target === target && (recolor.strength ?? 0) > 0) {
      return recolor;
    }
    return null;
  };

  const uvLayers = effectiveBase()
    .map((layer, rawIdx) => ({ layer, rawIdx }))
    .filter((item) => item.layer.target === 'custom_uv');

  const syncLayers = (updated: RecolorParams[]) => {
    onChangeRecolorLayers(updated);
    onChangeRecolor(() => updated[0] ?? { ...recolor, target: 'off' });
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
    const presetSwatch = RECOLOR_SWATCHES[(nextIdx + 6) % RECOLOR_SWATCHES.length];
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

        return (
          <div
            key={target}
            className={`flex flex-col gap-2.5 rounded-2xl border p-3.5 transition-colors ${
              enabled
                ? 'border-secondary/40 bg-secondary/5'
                : 'border-base-content/10 bg-base-200/25'
            }`}
          >
            <label className="flex cursor-pointer items-center justify-between gap-2">
              <span className="inline-flex items-center gap-2 text-xs font-semibold">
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
                        preset: target === 'hair' ? 'blue' : 'black',
                        target_hex: DEFAULT_SLOT_HEX[target],
                        strength: 85,
                        custom_uv_seed: null,
                      });
                    } else {
                      upsertSingleSlot(target, null);
                    }
                  }}
                />
                <span>{t(`glossy_skin.recolor_target_${target}`)}</span>
              </span>
              {enabled && (
                <span className="inline-flex items-center gap-1.5 text-[11px] font-mono">
                  <span
                    aria-hidden="true"
                    className="h-3 w-3 rounded-full border border-black/25"
                    style={{ backgroundColor: hex }}
                  />
                  {strength}%
                </span>
              )}
            </label>

            {enabled && active && (
              <>
                <div className="flex flex-wrap items-center gap-1.5">
                  {RECOLOR_SWATCHES.map((sw) => {
                    const isSwActive = preset === sw.id;
                    return (
                      <button
                        key={sw.id}
                        type="button"
                        disabled={busy}
                        className={`btn btn-xs h-7 min-h-7 gap-1 rounded-lg px-2 text-[11px] ${
                          isSwActive
                            ? 'btn-secondary shadow-sm'
                            : 'btn-ghost border border-base-content/10'
                        }`}
                        onClick={() =>
                          upsertSingleSlot(target, {
                            ...active,
                            preset: sw.id,
                            target_hex: sw.hex,
                          })
                        }
                      >
                        <span
                          aria-hidden="true"
                          className="h-2.5 w-2.5 rounded-full border border-black/25"
                          style={{ backgroundColor: sw.hex }}
                        />
                        <span>{t(`glossy_skin.recolor_color_${sw.id}`)}</span>
                      </button>
                    );
                  })}
                  <label className="btn btn-ghost btn-xs h-7 min-h-7 gap-1 rounded-lg border border-base-content/10 px-2 text-[11px]">
                    <input
                      type="color"
                      value={hex}
                      disabled={busy}
                      aria-label={t('glossy_skin.recolor_custom')}
                      className="h-3.5 w-4 cursor-pointer border-0 bg-transparent p-0"
                      onChange={(e) =>
                        upsertSingleSlot(target, {
                          ...active,
                          preset: 'custom',
                          target_hex: e.target.value,
                        })
                      }
                    />
                    <span>{t('glossy_skin.recolor_custom')}</span>
                  </label>
                </div>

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
              const layerHasSeed =
                Boolean(layer.custom_uv_seed) || (uvIdx === 0 && hasCustomUvSeed);
              return (
                <div
                  key={`${layer.custom_uv_seed ?? 'no-seed'}-${layer.target_hex}-${rawIdx}`}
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
                      <div className="flex flex-wrap items-center gap-1">
                        {RECOLOR_SWATCHES.map((sw) => (
                          <button
                            key={sw.id}
                            type="button"
                            disabled={busy}
                            className={`btn btn-xs h-6 min-h-6 gap-1 rounded-md px-1.5 text-[10px] ${
                              layer.preset === sw.id
                                ? 'btn-secondary'
                                : 'btn-ghost border border-base-content/10'
                            }`}
                            onClick={() =>
                              updateUvLayer(rawIdx, { preset: sw.id, target_hex: sw.hex })
                            }
                          >
                            <span
                              aria-hidden="true"
                              className="h-2 w-2 rounded-full border border-black/25"
                              style={{ backgroundColor: sw.hex }}
                            />
                            <span>{t(`glossy_skin.recolor_color_${sw.id}`)}</span>
                          </button>
                        ))}
                        <label className="btn btn-ghost btn-xs h-6 min-h-6 gap-1 rounded-md border border-base-content/10 px-1.5 text-[10px]">
                          <input
                            type="color"
                            value={layer.target_hex}
                            disabled={busy}
                            aria-label={t('glossy_skin.recolor_custom')}
                            className="h-3 w-3.5 cursor-pointer border-0 bg-transparent p-0"
                            onChange={(e) =>
                              updateUvLayer(rawIdx, {
                                preset: 'custom',
                                target_hex: e.target.value,
                              })
                            }
                          />
                        </label>
                      </div>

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
