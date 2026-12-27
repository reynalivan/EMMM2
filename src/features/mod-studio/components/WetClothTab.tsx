import { Loader2, RotateCcw, ScanSearch } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type {
  MaterialClusterInfo,
  MaterialSegmentResult,
  OutfitFinishPreset,
  StockingTargetMode,
  WetFxParams,
} from '@/shared/api/tauri/bindings.gen';
import {
  DEFAULT_STOCKING_TINT_HEX,
  DEFAULT_WET_FX,
  OUTFIT_FINISH_LIST,
  STOCKING_TINT_SWATCHES,
  WET_DEFAULTS,
  WET_PRESET_LIST,
} from './studioConstants';

const CLUSTER_K_OPTIONS = [3, 4, 6] as const;

interface WetClothTabProps {
  busy: boolean;
  hasEntries: boolean;
  hasUnmatchedNormalMap: boolean;
  wetFx: WetFxParams;
  outfitFinish: OutfitFinishPreset;
  stockingTintHex: string;
  stockingSheer: number;
  stockingTarget: StockingTargetMode;
  clusterK: number;
  clusterResult: MaterialSegmentResult | null;
  clusterBusy: boolean;
  selectedClusterIds: number[];
  onChangeWetFx: (updater: (prev: WetFxParams) => WetFxParams) => void;
  onChangeOutfitFinish: (preset: OutfitFinishPreset) => void;
  onChangeStockingTintHex: (hex: string) => void;
  onChangeStockingSheer: (val: number) => void;
  onChangeStockingTarget: (mode: StockingTargetMode) => void;
  onChangeClusterK: (k: number) => void;
  onDetectClusters: () => void;
  onToggleCluster: (cluster: MaterialClusterInfo) => void;
  onClearClusters: () => void;
  onResetTab: () => void;
}

export function WetClothTab({
  busy,
  hasEntries,
  hasUnmatchedNormalMap,
  wetFx,
  outfitFinish,
  stockingTintHex,
  stockingSheer,
  stockingTarget,
  clusterK,
  clusterResult,
  clusterBusy,
  selectedClusterIds,
  onChangeWetFx,
  onChangeOutfitFinish,
  onChangeStockingTintHex,
  onChangeStockingSheer,
  onChangeStockingTarget,
  onChangeClusterK,
  onDetectClusters,
  onToggleCluster,
  onClearClusters,
  onResetTab,
}: WetClothTabProps) {
  const { t } = useTranslation('common');

  const wetOpacity = wetFx.preset === 'off' ? 0 : Math.min(1, 0.25 + (wetFx.density / 100) * 0.75);
  const streakScale = 0.4 + (wetFx.streak / 100) * 1.1;
  const clothPreviewStyle = (() => {
    switch (outfitFinish) {
      case 'matte':
        return {
          backgroundImage: 'linear-gradient(145deg, #3f3f46 0%, #27272a 100%)',
        };
      case 'satin':
        return {
          backgroundImage:
            'radial-gradient(ellipse at 30% 25%, rgba(255,255,255,0.38) 0%, transparent 55%), linear-gradient(145deg, #4f46e5 0%, #1e1b4b 100%)',
        };
      case 'latex':
        return {
          backgroundImage:
            'radial-gradient(ellipse at 28% 22%, rgba(255,255,255,0.85) 0%, rgba(255,255,255,0.08) 28%, transparent 52%), linear-gradient(145deg, #27272a 0%, #09090b 100%)',
        };
      case 'metallic':
        return {
          backgroundImage:
            'linear-gradient(125deg, #94a3b8 0%, #f8fafc 28%, #475569 55%, #cbd5e1 80%, #334155 100%)',
        };
      default:
        return {
          backgroundImage: 'linear-gradient(145deg, #52525b 0%, #27272a 100%)',
        };
    }
  })();

  const stockingPreviewStyle = {
    backgroundImage:
      stockingSheer > 0
        ? `linear-gradient(145deg, color-mix(in srgb, ${stockingTintHex} ${Math.max(20, stockingSheer)}%, #f1c6a8) 0%, color-mix(in srgb, ${stockingTintHex} ${Math.min(95, stockingSheer + 20)}%, #b07d62) 100%)`
        : 'linear-gradient(145deg, #52525b 0%, #27272a 100%)',
  };

  return (
    <div className="flex flex-col gap-4">
      {/* Compact Live Wet, Cloth & Stocking Preview Swatches */}
      <div className="grid grid-cols-3 gap-2">
        <div className="flex items-center gap-2 rounded-xl border border-base-content/10 bg-base-200/30 p-2">
          <div
            aria-hidden="true"
            className="relative h-9 w-9 shrink-0 overflow-hidden rounded-lg border border-white/15"
            style={{
              backgroundImage:
                'radial-gradient(circle at 30% 25%, #f6d5be 0%, #c98f6d 65%, #7c4d35 100%)',
            }}
          >
            {wetFx.preset !== 'off' && (
              <span
                className="pointer-events-none absolute inset-0"
                style={{
                  opacity: wetOpacity,
                  backgroundImage: `radial-gradient(circle at 28% 30%, rgba(255,255,255,0.9) 0 1.5px, transparent 2px), radial-gradient(circle at 68% 22%, rgba(255,255,255,0.8) 0 1.5px, transparent 2px), radial-gradient(circle at 52% 62%, rgba(255,255,255,0.75) 0 1.2px, transparent 2px), linear-gradient(180deg, rgba(255,255,255,0.35) 0%, rgba(255,255,255,0) ${Math.min(100, 40 * streakScale)}%)`,
                }}
              />
            )}
          </div>
          <div className="min-w-0">
            <div className="truncate text-[10px] font-semibold opacity-70">
              {t('glossy_skin.wet_label')}
            </div>
            <div className="truncate text-[11px] font-medium">
              {t(`glossy_skin.wet_${wetFx.preset}`)}
            </div>
          </div>
        </div>
        <div className="flex items-center gap-2 rounded-xl border border-base-content/10 bg-base-200/30 p-2">
          <div
            aria-hidden="true"
            className="h-9 w-9 shrink-0 rounded-lg border border-white/15"
            style={clothPreviewStyle}
          />
          <div className="min-w-0">
            <div className="truncate text-[10px] font-semibold opacity-70">
              {t('glossy_skin.outfit_label')}
            </div>
            <div className="truncate text-[11px] font-medium">
              {t(`glossy_skin.outfit_${outfitFinish}`)}
            </div>
          </div>
        </div>
        <div className="flex items-center gap-2 rounded-xl border border-base-content/10 bg-base-200/30 p-2">
          <div
            aria-hidden="true"
            className="h-9 w-9 shrink-0 rounded-lg border border-white/15"
            style={stockingPreviewStyle}
          />
          <div className="min-w-0">
            <div className="truncate text-[10px] font-semibold opacity-70">
              {t('glossy_skin.outfit_stocking_sheen')}
            </div>
            <div className="truncate text-[11px] font-medium">
              {stockingSheer > 0 ? `${stockingSheer}%` : t('glossy_skin.outfit_off')}
            </div>
          </div>
        </div>
      </div>

      <div className="flex flex-col gap-3.5 rounded-2xl border border-base-content/10 bg-base-200/35 p-4 sm:p-5">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <span className="text-[13px] font-semibold">{t('glossy_skin.wet_label')}</span>
          <button
            type="button"
            className="btn btn-ghost btn-sm gap-1.5 opacity-75 hover:opacity-100"
            disabled={busy}
            title={t('glossy_skin.reset_tab')}
            onClick={onResetTab}
          >
            <RotateCcw size={13} aria-hidden="true" />
            <span className="text-xs">{t('glossy_skin.reset_tab')}</span>
          </button>
        </div>
        <div className="inline-flex flex-wrap items-center gap-1 rounded-xl bg-base-300/60 p-1">
          {WET_PRESET_LIST.map((preset) => (
            <button
              key={preset}
              type="button"
              disabled={busy}
              className={`btn btn-sm h-8 min-h-8 flex-1 px-2.5 text-xs ${wetFx.preset === preset ? 'btn-info shadow-sm' : 'btn-ghost'}`}
              onClick={() => {
                if (preset === 'off') {
                  onChangeWetFx(() => DEFAULT_WET_FX);
                } else {
                  const d = WET_DEFAULTS[preset];
                  onChangeWetFx((prev) => ({
                    ...prev,
                    preset,
                    density: d.density,
                    streak: d.streak,
                  }));
                }
              }}
            >
              {t(`glossy_skin.wet_${preset}`)}
            </button>
          ))}
        </div>

        {wetFx.preset !== 'off' && (
          <>
            {hasUnmatchedNormalMap && (
              <p className="rounded-xl border border-info/25 bg-info/10 px-3 py-2 text-[11px] text-info">
                {t('glossy_skin.unmatched_normal_hint')}
              </p>
            )}
            <label className="flex flex-col gap-1.5 text-xs">
              <div className="flex items-center justify-between">
                <span className="font-medium opacity-75">{t('glossy_skin.wet_density')}</span>
                <span className="font-mono font-semibold">{wetFx.density}%</span>
              </div>
              <input
                type="range"
                min={10}
                max={100}
                step={5}
                value={wetFx.density}
                disabled={busy}
                className="range range-info range-sm w-full"
                onChange={(e) =>
                  onChangeWetFx((prev) => ({ ...prev, density: Number(e.target.value) }))
                }
              />
            </label>
            <label className="flex flex-col gap-1.5 text-xs">
              <div className="flex items-center justify-between">
                <span className="font-medium opacity-75">{t('glossy_skin.wet_streak')}</span>
                <span className="font-mono font-semibold">{wetFx.streak}%</span>
              </div>
              <input
                type="range"
                min={0}
                max={100}
                step={5}
                value={wetFx.streak}
                disabled={busy}
                className="range range-info range-sm w-full"
                onChange={(e) =>
                  onChangeWetFx((prev) => ({ ...prev, streak: Number(e.target.value) }))
                }
              />
            </label>
            <div className="flex flex-wrap items-center gap-4 pt-1">
              <label className="flex cursor-pointer items-center gap-2 text-xs">
                <input
                  type="checkbox"
                  className="checkbox checkbox-info checkbox-sm"
                  checked={wetFx.wet_clothes ?? false}
                  disabled={busy}
                  onChange={(e) =>
                    onChangeWetFx((prev) => ({ ...prev, wet_clothes: e.target.checked }))
                  }
                />
                <span>{t('glossy_skin.wet_clothes')}</span>
              </label>
              {wetFx.wet_clothes && (
                <label className="flex flex-1 items-center gap-2.5 text-xs">
                  <span className="opacity-75">{t('glossy_skin.sheer_damp')}</span>
                  <input
                    type="range"
                    min={0}
                    max={30}
                    step={5}
                    value={wetFx.sheer_damp ?? 0}
                    disabled={busy}
                    className="range range-info range-sm max-w-36 flex-1"
                    onChange={(e) =>
                      onChangeWetFx((prev) => ({ ...prev, sheer_damp: Number(e.target.value) }))
                    }
                  />
                  <span className="w-9 text-right font-mono font-semibold">
                    {wetFx.sheer_damp ?? 0}%
                  </span>
                </label>
              )}
            </div>
          </>
        )}
      </div>

      <div className="flex flex-col gap-3 rounded-2xl border border-base-content/10 bg-base-200/35 p-4 sm:p-5">
        <span className="text-[13px] font-semibold">{t('glossy_skin.outfit_label')}</span>
        <div className="inline-flex flex-wrap items-center gap-1 rounded-xl bg-base-300/60 p-1">
          {OUTFIT_FINISH_LIST.map((preset) => (
            <button
              key={preset}
              type="button"
              disabled={busy}
              className={`btn btn-sm h-8 min-h-8 px-2.5 text-xs ${outfitFinish === preset ? 'btn-primary shadow-sm' : 'btn-ghost'}`}
              onClick={() => onChangeOutfitFinish(preset)}
            >
              {t(`glossy_skin.outfit_${preset}`)}
            </button>
          ))}
        </div>
        <p className="text-[10px] opacity-60">{t('glossy_skin.outfit_hint')}</p>
      </div>

      {/* Dedicated Stocking / Nylon Tint Card (independent of Cloth Finish) */}
      <div className="flex flex-col gap-3 rounded-2xl border border-base-content/10 bg-base-200/35 p-4 sm:p-5">
        <div className="flex items-center justify-between gap-2">
          <span className="text-[13px] font-semibold">
            {t('glossy_skin.outfit_stocking_sheen')}
          </span>
          <button
            type="button"
            disabled={busy}
            aria-pressed={stockingSheer > 0}
            className={`btn btn-xs h-7 min-h-7 px-3 ${
              stockingSheer > 0
                ? 'btn-primary shadow-sm'
                : 'btn-ghost border border-base-content/15'
            }`}
            onClick={() => onChangeStockingSheer(stockingSheer > 0 ? 0 : 55)}
          >
            {stockingSheer > 0 ? `${stockingSheer}%` : t('glossy_skin.outfit_off')}
          </button>
        </div>
        {stockingSheer > 0 && (
          <div className="flex flex-col gap-2.5 border-t border-base-content/10 pt-2.5">
            <div className="flex flex-wrap items-center gap-2">
              <span className="w-20 shrink-0 text-[11px] opacity-65">
                {t('glossy_skin.stocking_tint')}
              </span>
              <div className="flex flex-wrap items-center gap-1">
                {STOCKING_TINT_SWATCHES.map((sw) => (
                  <button
                    key={sw.id}
                    type="button"
                    disabled={busy}
                    className={`btn btn-xs h-6 min-h-6 gap-1 px-2 text-[10px] ${
                      stockingTintHex.toLowerCase() === sw.hex.toLowerCase()
                        ? 'btn-primary'
                        : 'btn-ghost border border-base-content/10'
                    }`}
                    onClick={() => onChangeStockingTintHex(sw.hex)}
                  >
                    <span
                      aria-hidden="true"
                      className="h-2.5 w-2.5 rounded-full border border-black/25"
                      style={{ backgroundColor: sw.hex }}
                    />
                    {t(`glossy_skin.stocking_${sw.id}`)}
                  </button>
                ))}
                <input
                  type="color"
                  disabled={busy}
                  aria-label={t('glossy_skin.stocking_tint')}
                  value={stockingTintHex || DEFAULT_STOCKING_TINT_HEX}
                  className="h-6 w-7 cursor-pointer rounded border border-base-content/15 bg-transparent p-0"
                  onChange={(e) => onChangeStockingTintHex(e.target.value)}
                />
              </div>
            </div>
            <label className="flex items-center gap-2 text-[11px]">
              <span className="w-20 shrink-0 opacity-65">{t('glossy_skin.stocking_sheer')}</span>
              <input
                type="range"
                min={5}
                max={100}
                step={5}
                value={stockingSheer}
                disabled={busy}
                className="range range-primary range-xs flex-1"
                onChange={(e) => onChangeStockingSheer(Number(e.target.value))}
              />
              <span className="w-9 text-right font-mono font-semibold">{`${stockingSheer}%`}</span>
            </label>
            <div className="flex items-center gap-2 text-[11px]">
              <span className="w-20 shrink-0 opacity-65">{t('glossy_skin.stocking_target')}</span>
              <div className="grid flex-1 grid-cols-3 gap-1 rounded-lg bg-base-300/50 p-0.5">
                {(['auto', 'leg_skin', 'leg_cloth'] as const).map((mode) => (
                  <button
                    key={mode}
                    type="button"
                    disabled={busy}
                    className={`btn btn-xs h-6 min-h-6 px-1.5 text-[10px] ${
                      stockingTarget === mode ? 'btn-primary shadow-sm' : 'btn-ghost'
                    }`}
                    onClick={() => onChangeStockingTarget(mode)}
                  >
                    {t(`glossy_skin.stocking_target_${mode}`)}
                  </button>
                ))}
              </div>
            </div>
          </div>
        )}
      </div>

      <div className="flex flex-col gap-3 rounded-2xl border border-base-content/10 bg-base-200/25 p-4">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <span className="text-xs font-semibold opacity-85">{t('glossy_skin.cluster_title')}</span>
          <button
            type="button"
            className="btn btn-outline btn-sm gap-1.5"
            disabled={clusterBusy || busy || !hasEntries}
            onClick={onDetectClusters}
          >
            {clusterBusy ? (
              <Loader2 size={13} className="animate-spin" aria-hidden="true" />
            ) : (
              <ScanSearch size={13} aria-hidden="true" />
            )}
            {t('glossy_skin.cluster_detect')}
          </button>
        </div>
        {clusterResult && (
          <div className="flex flex-wrap items-center gap-1.5">
            {clusterResult.clusters.map((cluster) => {
              const active = selectedClusterIds.includes(cluster.id);
              return (
                <button
                  key={cluster.id}
                  type="button"
                  aria-pressed={active}
                  className={`badge badge-xs cursor-pointer gap-1 py-2 ${
                    active ? 'badge-primary' : 'badge-outline hover:badge-primary'
                  }`}
                  title={t('glossy_skin.cluster_chip_hint')}
                  onClick={() => onToggleCluster(cluster)}
                >
                  <span
                    aria-hidden="true"
                    className="h-2 w-2 rounded-full border border-black/20"
                    style={{ backgroundColor: cluster.swatch_hex }}
                  />
                  <span>{t(`glossy_skin.cluster_${cluster.label}`)}</span>
                  <span className="font-mono opacity-70">{cluster.coverage_pct.toFixed(1)}%</span>
                </button>
              );
            })}
            {selectedClusterIds.length > 0 && (
              <button
                type="button"
                className="btn btn-ghost btn-xs h-5 min-h-5 px-1.5 text-[10px]"
                onClick={onClearClusters}
              >
                {t('actions.clear')}
              </button>
            )}
          </div>
        )}
        <details className="pt-0.5">
          <summary className="cursor-pointer select-none text-[10px] opacity-60 hover:opacity-100">
            {t('glossy_skin.advanced_options')}
          </summary>
          <div className="flex items-center gap-2 pt-1.5">
            <span className="text-[10px] opacity-65">{t('glossy_skin.cluster_k_label')}:</span>
            <div className="inline-flex items-center gap-0.5 rounded-lg bg-base-300/60 p-0.5">
              {CLUSTER_K_OPTIONS.map((kOpt) => (
                <button
                  key={kOpt}
                  type="button"
                  disabled={clusterBusy || busy}
                  className={`btn btn-xs h-4 min-h-4 px-1.5 text-[10px] ${
                    clusterK === kOpt ? 'btn-neutral shadow-sm' : 'btn-ghost'
                  }`}
                  onClick={() => onChangeClusterK(kOpt)}
                >
                  {kOpt}
                </button>
              ))}
            </div>
          </div>
        </details>
      </div>
    </div>
  );
}
