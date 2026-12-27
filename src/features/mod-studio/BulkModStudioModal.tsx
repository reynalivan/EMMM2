import { useEffect, useRef, useState } from 'react';
import { CheckCircle2, Info, Loader2, RotateCcw, Sparkles, X, XCircle } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { commands } from '@/shared/api/tauri/bindings';
import type {
  GlossyPreset,
  GlossySkinParams,
  OutfitFinishPreset,
  RecolorParams,
  SkinHighlightTone,
  SkinTanUndertone,
  StockingTargetMode,
  WetFxParams,
  WetPreset,
} from '@/shared/api/tauri/bindings.gen';
import { formatAppError } from '@/shared/lib/appError';
import { AppModal } from '@/shared/ui/components/ui/AppModal';
import { toast } from '@/shared/ui/toast';
import {
  DEFAULT_RECOLOR,
  DEFAULT_STOCKING_TINT_HEX,
  DEFAULT_VARIANT_HOTKEY,
  DEFAULT_WET_FX,
  FINISH_LIST,
  GAME_TYPE_ZZMI,
  isPresetLevel,
  LEVEL_DEFAULTS,
  LEVEL_LIST,
  OUTFIT_FINISH_LIST,
  WET_DEFAULTS,
  WET_PRESET_LIST,
  type GlossyFinish,
} from './components/studioConstants';
import { loadSavedRecipes, type StudioRecipePreset } from './components/presetStorage';
import { firstCustomUvSeed } from './lib/studioControlMappers';
import { getActiveRecolorLayers, isHairEntryPath, normalizeOutfit } from './lib/studioDomain';
import type { ModStudioTarget } from './store';

type ItemStatus = 'pending' | 'running' | 'applied' | 'restored' | 'skipped' | 'failed';

interface BulkModStudioModalProps {
  targets: ModStudioTarget[];
  onClose: () => void;
  onMutated?: (gameId: string, folderPath: string) => void;
}

export function BulkModStudioModal({ targets, onClose, onMutated }: BulkModStudioModalProps) {
  const { t } = useTranslation('common');
  const [level, setLevel] = useState<GlossyPreset>('level_3');
  const [finish, setFinish] = useState<GlossyFinish>('smooth');
  const [customRedIntensity, setCustomRedIntensity] = useState<number | null>(null);
  const [customBlueSharpness, setCustomBlueSharpness] = useState<number | null>(null);
  const [skinTanAmount, setSkinTanAmount] = useState(0);
  const [outfitFinish, setOutfitFinish] = useState<OutfitFinishPreset>('off');
  const [wetPreset, setWetPreset] = useState<WetPreset>('off');
  const [recipes] = useState<StudioRecipePreset[]>(() => loadSavedRecipes());
  const [activeRecipeName, setActiveRecipeName] = useState<string | null>(null);
  const [activeRecipeHasBodyShape, setActiveRecipeHasBodyShape] = useState(false);
  const [skinContourAmount, setSkinContourAmount] = useState(0);
  const [skinHighlightIntensity, setSkinHighlightIntensity] = useState<number | null>(null);
  const [skinHighlightTone, setSkinHighlightTone] = useState<SkinHighlightTone>('auto');
  const [skinTanUndertone, setSkinTanUndertone] = useState<SkinTanUndertone>('warm');
  const [wetFxOverride, setWetFxOverride] = useState<WetFxParams | null>(null);
  const [recolorOverride, setRecolorOverride] = useState<RecolorParams>(DEFAULT_RECOLOR);
  const [recolorLayersOverride, setRecolorLayersOverride] = useState<RecolorParams[]>([]);
  const [stockingTintHex, setStockingTintHex] = useState<string>(DEFAULT_STOCKING_TINT_HEX);
  const [stockingSheer, setStockingSheer] = useState(0);
  const [stockingTarget, setStockingTarget] = useState<StockingTargetMode>('auto');
  const [variantMode, setVariantMode] = useState(false);
  const [busy, setBusy] = useState(false);
  const [completed, setCompleted] = useState(0);
  const [statuses, setStatuses] = useState<Record<string, ItemStatus>>(() =>
    Object.fromEntries(targets.map((item) => [item.folderPath, 'pending' as ItemStatus])),
  );
  const cancelRef = useRef(false);
  const mountedRef = useRef(true);
  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      cancelRef.current = true;
    };
  }, []);

  const activeRecolorLayers = getActiveRecolorLayers(recolorLayersOverride, recolorOverride);
  const hasHiddenOverrides =
    skinContourAmount > 0 ||
    (skinHighlightIntensity ?? 0) > 0 ||
    skinHighlightTone !== 'auto' ||
    stockingSheer > 0 ||
    stockingTarget !== 'auto' ||
    activeRecolorLayers.length > 0 ||
    wetFxOverride !== null ||
    level === 'custom';

  const isRestoreNormal =
    level === 'none' &&
    skinTanAmount === 0 &&
    skinContourAmount === 0 &&
    (skinHighlightIntensity ?? 0) === 0 &&
    outfitFinish === 'off' &&
    stockingSheer === 0 &&
    wetPreset === 'off' &&
    activeRecolorLayers.length === 0;

  const clearRecipeOverrides = () => {
    setActiveRecipeName(null);
    setActiveRecipeHasBodyShape(false);
    setSkinContourAmount(0);
    setSkinHighlightIntensity(null);
    setSkinHighlightTone('auto');
    setStockingSheer(0);
    setStockingTintHex(DEFAULT_STOCKING_TINT_HEX);
    setStockingTarget('auto');
    setWetFxOverride(null);
    setRecolorOverride(DEFAULT_RECOLOR);
    setRecolorLayersOverride([]);
    setCustomRedIntensity(null);
    setCustomBlueSharpness(null);
    if (level === 'custom') setLevel('level_3');
  };

  const resetToOriginal = () => {
    clearRecipeOverrides();
    setLevel('none');
    setFinish('smooth');
    setSkinTanAmount(0);
    setSkinTanUndertone('warm');
    setOutfitFinish('off');
    setWetPreset('off');
  };

  const applyRecipe = (recipe: StudioRecipePreset) => {
    const { outfitFinish: nextOutfit, stockingSheer: nextSheer } = normalizeOutfit(
      recipe.outfitFinish,
      recipe.stockingSheer,
    );
    const nextLayers = getActiveRecolorLayers(recipe.recolorLayers, recipe.recolor);
    setActiveRecipeName(recipe.name);
    setActiveRecipeHasBodyShape(Boolean(recipe.bodyShape));
    setLevel(recipe.level);
    setFinish(recipe.finish);
    setCustomRedIntensity(recipe.redIntensity ?? null);
    setCustomBlueSharpness(recipe.blueSharpness ?? null);
    setSkinTanAmount(recipe.skinTanAmount);
    setSkinContourAmount(recipe.skinContourAmount);
    setSkinHighlightIntensity(recipe.skinHighlightIntensity ?? null);
    setSkinHighlightTone(recipe.skinHighlightTone ?? 'auto');
    setSkinTanUndertone(recipe.skinTanUndertone);
    setOutfitFinish(nextOutfit);
    setWetPreset(recipe.wetFx.preset);
    setWetFxOverride(recipe.wetFx);
    setRecolorOverride(nextLayers[0] ?? recipe.recolor);
    setRecolorLayersOverride(nextLayers);
    setStockingTintHex(recipe.stockingTintHex ?? DEFAULT_STOCKING_TINT_HEX);
    setStockingSheer(nextSheer);
    setStockingTarget(recipe.stockingTarget ?? 'auto');
    toast.success(t('glossy_skin.recipe_applied', { name: recipe.name }));
  };

  const handleRun = async () => {
    cancelRef.current = false;
    setBusy(true);
    setCompleted(0);
    setStatuses(
      Object.fromEntries(targets.map((item) => [item.folderPath, 'pending' as ItemStatus])),
    );

    let okCount = 0;
    let skipCount = 0;
    let failCount = 0;

    try {
      for (let i = 0; i < targets.length; i += 1) {
        if (cancelRef.current || !mountedRef.current) break;
        const item = targets[i]!;
        setStatuses((prev) => ({ ...prev, [item.folderPath]: 'running' }));

        try {
          if (isRestoreNormal) {
            const rev = await commands.glossySkinRevert(item.gameId, item.folderPath);
            if (!mountedRef.current) break;
            if (rev.failed > 0 && rev.restored === 0) {
              failCount += 1;
              setStatuses((prev) => ({ ...prev, [item.folderPath]: 'failed' }));
            } else if (rev.restored > 0) {
              okCount += 1;
              setStatuses((prev) => ({ ...prev, [item.folderPath]: 'restored' }));
              onMutated?.(item.gameId, item.folderPath);
            } else {
              skipCount += 1;
              setStatuses((prev) => ({ ...prev, [item.folderPath]: 'skipped' }));
            }
          } else {
            const plan = await commands.glossySkinPreview(item.gameId, item.folderPath);
            if (!mountedRef.current) break;
            if (!plan.supported || plan.entries.length === 0) {
              skipCount += 1;
              setStatuses((prev) => ({ ...prev, [item.folderPath]: 'skipped' }));
            } else {
              const selectedSet = new Set(
                plan.entries.filter((e) => e.recommended).map((e) => e.rel_path),
              );
              if (activeRecolorLayers.some((l) => l.target === 'hair')) {
                for (const entry of plan.entries) {
                  if (isHairEntryPath(entry.rel_path, plan.game_type)) {
                    selectedSet.add(entry.rel_path);
                  }
                }
              }
              const selectedPaths =
                selectedSet.size > 0
                  ? Array.from(selectedSet)
                  : plan.entries.map((e) => e.rel_path);

              const usesRedAndBlue = plan.game_type !== GAME_TYPE_ZZMI;
              const cfg = isPresetLevel(level) ? LEVEL_DEFAULTS[level] : null;
              const redIntensity = cfg
                ? cfg.r
                : level === 'custom'
                  ? (customRedIntensity ?? LEVEL_DEFAULTS.level_3.r)
                  : 0;
              const blueSharpness = cfg
                ? usesRedAndBlue
                  ? cfg.gimiB
                  : cfg.zzmiB
                : level === 'custom'
                  ? (customBlueSharpness ??
                    (usesRedAndBlue ? LEVEL_DEFAULTS.level_3.gimiB : LEVEL_DEFAULTS.level_3.zzmiB))
                  : 0;

              const params: GlossySkinParams = {
                preset: level,
                scope: 'auto_skin',
                preserve_shadows: true,
                grainy: finish === 'wet',
                red_intensity: redIntensity,
                blue_sharpness: blueSharpness,
                grain_spread: 24,
                generate_mipmaps: true,
                black_edge_suppression: 'auto_high',
                skin_texture_overlay: finish === 'pores',
                skin_tan_amount: Math.max(0, skinTanAmount),
                skin_tan_undertone: skinTanUndertone,
                auto_sync_face: true,
                preserve_blush: true,
                subtle_face_gloss: false,
                skin_brighten_amount: skinTanAmount < 0 ? Math.abs(skinTanAmount) : 0,
                skin_contour_amount: skinContourAmount,
                skin_highlight_intensity: skinHighlightIntensity,
                skin_highlight_tone: skinHighlightTone,
                outfit_finish: outfitFinish,
                wet_fx:
                  wetPreset === 'off'
                    ? DEFAULT_WET_FX
                    : wetFxOverride && wetFxOverride.preset === wetPreset
                      ? wetFxOverride
                      : {
                          preset: wetPreset,
                          density: WET_DEFAULTS[wetPreset].density,
                          streak: WET_DEFAULTS[wetPreset].streak,
                          wet_clothes: false,
                          sheer_damp: 0,
                        },
                recolor: activeRecolorLayers[0] ?? recolorOverride,
                recolor_layers: activeRecolorLayers,
                custom_uv_seed: firstCustomUvSeed(activeRecolorLayers),
                stocking_tint_hex: stockingSheer > 0 ? stockingTintHex : null,
                stocking_sheer: stockingSheer,
                stocking_target: stockingTarget,
                variant_mode: variantMode,
                variant_hotkey: variantMode ? DEFAULT_VARIANT_HOTKEY : null,
              };
              const res = await commands.glossySkinApply(
                item.gameId,
                item.folderPath,
                selectedPaths,
                params,
              );
              if (!mountedRef.current) break;
              if (res.failed > 0 && res.applied === 0) {
                failCount += 1;
                setStatuses((prev) => ({ ...prev, [item.folderPath]: 'failed' }));
              } else if (res.applied > 0) {
                okCount += 1;
                setStatuses((prev) => ({ ...prev, [item.folderPath]: 'applied' }));
                onMutated?.(item.gameId, item.folderPath);
              } else {
                skipCount += 1;
                setStatuses((prev) => ({ ...prev, [item.folderPath]: 'skipped' }));
              }
            }
          }
        } catch (err) {
          failCount += 1;
          if (mountedRef.current) {
            setStatuses((prev) => ({ ...prev, [item.folderPath]: 'failed' }));
            toast.error(formatAppError(err));
          }
        }

        if (mountedRef.current) {
          setCompleted(i + 1);
        }
      }
    } finally {
      if (mountedRef.current) {
        setBusy(false);
      }
    }

    if (!mountedRef.current) return;
    const summaryText = t('glossy_skin.bulk_summary', {
      completed: okCount,
      skipped: skipCount,
      failed: failCount,
    });
    if (cancelRef.current) {
      toast.warning(summaryText);
    } else {
      toast.success(summaryText);
    }
  };

  const renderSegmentRow = <T extends string>(
    label: string,
    items: readonly T[],
    selected: T,
    activeClass: string,
    labelFor: (item: T) => string,
    onSelect: (item: T) => void,
    labelWidth = 'w-16',
  ) => (
    <div className="flex flex-wrap items-center gap-2">
      <span className={`${labelWidth} shrink-0 text-[11px] opacity-65`}>{label}</span>
      <div className="inline-flex flex-wrap items-center gap-0.5 rounded-lg bg-base-300/50 p-0.5">
        {items.map((item) => (
          <button
            key={item}
            type="button"
            disabled={busy}
            className={`btn btn-xs ${selected === item ? `${activeClass} shadow-sm` : 'btn-ghost'}`}
            onClick={() => onSelect(item)}
          >
            {labelFor(item)}
          </button>
        ))}
      </div>
    </div>
  );

  return (
    <AppModal
      open
      size="sm"
      portalTarget="body"
      disableClose={busy}
      ariaLabel={t('glossy_skin.bulk_title', { count: targets.length })}
      onClose={onClose}
      title={
        <span className="flex items-center gap-2 text-sm font-semibold">
          <Sparkles size={16} className="text-primary" aria-hidden="true" />
          {t('glossy_skin.bulk_title', { count: targets.length })}
        </span>
      }
      footerClassName="flex items-center justify-end gap-2 border-t border-base-content/10 bg-base-200/30 px-4 py-3 sm:px-5"
      footer={
        <>
          {busy ? (
            <button
              type="button"
              className="btn btn-error btn-outline btn-xs"
              onClick={() => {
                cancelRef.current = true;
              }}
            >
              {t('glossy_skin.bulk_cancel')}
            </button>
          ) : (
            <button type="button" className="btn btn-ghost btn-xs" onClick={onClose}>
              {t('actions.close')}
            </button>
          )}
          <button
            type="button"
            className={`btn btn-xs ${isRestoreNormal ? 'btn-neutral' : 'btn-primary'}`}
            disabled={busy || targets.length === 0}
            onClick={() => void handleRun()}
          >
            {isRestoreNormal
              ? t('glossy_skin.bulk_revert_all')
              : level === 'none' && skinTanAmount === 0
                ? t('glossy_skin.apply_material_fx', { count: targets.length })
                : level === 'none'
                  ? skinTanAmount < 0
                    ? t('glossy_skin.apply_brighten', {
                        pct: Math.abs(skinTanAmount),
                        count: targets.length,
                      })
                    : t('glossy_skin.apply_tan', { pct: skinTanAmount, count: targets.length })
                  : t('glossy_skin.bulk_apply_all', {
                      level: isPresetLevel(level)
                        ? LEVEL_DEFAULTS[level].shortLabel
                        : t('glossy_skin.summary_custom'),
                    })}
          </button>
        </>
      }
    >
      <div className="flex flex-col gap-3 text-xs">
        <div className="flex flex-wrap items-center gap-1.5 rounded-lg border border-base-content/10 bg-base-200/30 p-2">
          <span className="text-[11px] font-medium text-base-content/60">
            {t('glossy_skin.presets_label')}:
          </span>
          {recipes.map((recipe) => (
            <button
              key={recipe.id}
              type="button"
              disabled={busy}
              aria-pressed={activeRecipeName === recipe.name}
              className={`btn btn-xs px-2.5 text-[11px] ${
                activeRecipeName === recipe.name
                  ? 'btn-primary'
                  : 'btn-ghost border border-base-content/10 hover:btn-primary'
              }`}
              onClick={() => applyRecipe(recipe)}
            >
              {recipe.name}
            </button>
          ))}
        </div>

        {(activeRecipeName || hasHiddenOverrides) && (
          <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-primary/25 bg-primary/8 px-2.5 py-1.5 text-[11px]">
            <span className="min-w-0 flex-1 truncate font-medium">
              {activeRecipeName
                ? t('glossy_skin.bulk_active_recipe', { name: activeRecipeName })
                : t('glossy_skin.bulk_recipe_overrides_active')}
            </span>
            <div className="flex shrink-0 items-center gap-1">
              <button
                type="button"
                disabled={busy}
                className="btn btn-ghost btn-xs h-6 min-h-6 gap-1 px-2 text-[10px]"
                onClick={clearRecipeOverrides}
              >
                <X size={11} aria-hidden="true" />
                {t('glossy_skin.bulk_clear_recipe')}
              </button>
              <button
                type="button"
                disabled={busy}
                className="btn btn-outline btn-xs h-6 min-h-6 gap-1 px-2 text-[10px]"
                onClick={resetToOriginal}
              >
                <RotateCcw size={11} aria-hidden="true" />
                {t('glossy_skin.bulk_reset_original')}
              </button>
            </div>
          </div>
        )}

        {activeRecipeHasBodyShape && (
          <div className="flex items-start gap-2 rounded-lg border border-info/25 bg-info/10 px-2.5 py-1.5 text-[11px] text-info">
            <Info size={13} className="mt-0.5 shrink-0" aria-hidden="true" />
            <span>{t('glossy_skin.bulk_body_shape_ignored')}</span>
          </div>
        )}

        <div className="inline-flex flex-wrap items-center gap-0.5 rounded-lg bg-base-300/60 p-0.5">
          <button
            type="button"
            disabled={busy}
            className={`btn btn-xs ${level === 'none' ? 'btn-neutral shadow-sm' : 'btn-ghost'}`}
            onClick={() => {
              setActiveRecipeName(null);
              setActiveRecipeHasBodyShape(false);
              setCustomRedIntensity(null);
              setCustomBlueSharpness(null);
              setLevel('none');
            }}
          >
            {t('glossy_skin.levels.off')}
          </button>
          {LEVEL_LIST.map((key) => (
            <button
              key={key}
              type="button"
              disabled={busy}
              title={t(`glossy_skin.levels.${LEVEL_DEFAULTS[key].i18nKey}`)}
              className={`btn btn-xs ${level === key ? 'btn-primary shadow-sm' : 'btn-ghost'}`}
              onClick={() => {
                setActiveRecipeName(null);
                setActiveRecipeHasBodyShape(false);
                setCustomRedIntensity(null);
                setCustomBlueSharpness(null);
                setLevel(key);
              }}
            >
              {LEVEL_DEFAULTS[key].shortLabel}
            </button>
          ))}
        </div>

        {level !== 'none' &&
          renderSegmentRow(
            t('glossy_skin.finish'),
            FINISH_LIST,
            finish,
            'btn-secondary',
            (item) => t(`glossy_skin.finish_${item}`),
            (item) => {
              setActiveRecipeName(null);
              setActiveRecipeHasBodyShape(false);
              setFinish(item);
            },
            'w-12',
          )}

        <label className="flex flex-col gap-1">
          <div className="flex items-center justify-between text-[11px]">
            <span className="opacity-65">{t('glossy_skin.skin_tan')}</span>
            <span className="font-semibold tabular-nums">{skinTanAmount}%</span>
          </div>
          <input
            type="range"
            min={-100}
            max={100}
            step={5}
            value={skinTanAmount}
            disabled={busy}
            aria-label={t('glossy_skin.skin_tan')}
            className="range range-accent range-xs"
            onChange={(e) => {
              setActiveRecipeName(null);
              setActiveRecipeHasBodyShape(false);
              setSkinTanAmount(Number(e.target.value));
            }}
          />
        </label>

        {renderSegmentRow(
          t('glossy_skin.wet_label'),
          WET_PRESET_LIST,
          wetPreset,
          'btn-info',
          (preset) => t(`glossy_skin.wet_${preset}`),
          (preset) => {
            setActiveRecipeName(null);
            setActiveRecipeHasBodyShape(false);
            setWetFxOverride(null);
            setWetPreset(preset);
          },
        )}

        {renderSegmentRow(
          t('glossy_skin.outfit_label'),
          OUTFIT_FINISH_LIST,
          outfitFinish,
          'btn-primary',
          (preset) => t(`glossy_skin.outfit_${preset}`),
          (preset) => {
            setActiveRecipeName(null);
            setActiveRecipeHasBodyShape(false);
            setOutfitFinish(preset);
          },
        )}

        {!isRestoreNormal && (
          <label className="flex cursor-pointer items-center gap-2 text-[11px] opacity-85">
            <input
              type="checkbox"
              className="toggle toggle-xs toggle-primary"
              checked={variantMode}
              disabled={busy}
              onChange={(e) => setVariantMode(e.target.checked)}
            />
            <span>{t('glossy_skin.variant_mode_label')}</span>
          </label>
        )}

        {(busy || completed > 0) && (
          <div className="flex flex-col gap-1">
            <div className="flex justify-between text-[11px] opacity-75">
              <span>
                {t('glossy_skin.bulk_progress', { done: completed, total: targets.length })}
              </span>
              <span className="tabular-nums">
                {Math.round((completed / Math.max(1, targets.length)) * 100)}%
              </span>
            </div>
            <progress
              className="progress progress-primary w-full"
              value={completed}
              max={targets.length}
            />
          </div>
        )}

        <div className="max-h-48 divide-y divide-base-content/10 overflow-y-auto rounded-lg border border-base-content/10">
          {targets.map((item) => {
            const status = statuses[item.folderPath] ?? 'pending';
            return (
              <div
                key={item.folderPath}
                className="flex items-center justify-between gap-2 px-3 py-2"
              >
                <span className="min-w-0 truncate" title={item.folderPath}>
                  {item.folderName}
                </span>
                <span className="shrink-0">
                  {status === 'running' && (
                    <Loader2 size={12} className="inline animate-spin text-primary" />
                  )}
                  {(status === 'applied' || status === 'restored') && (
                    <span className="inline-flex items-center gap-1 text-success">
                      <CheckCircle2 size={12} />
                      {t(`glossy_skin.status_${status}`)}
                    </span>
                  )}
                  {status === 'failed' && (
                    <span className="inline-flex items-center gap-1 text-error">
                      <XCircle size={12} />
                      {t('glossy_skin.status_failed')}
                    </span>
                  )}
                  {(status === 'pending' || status === 'skipped') && (
                    <span className="opacity-60">{t(`glossy_skin.status_${status}`)}</span>
                  )}
                </span>
              </div>
            );
          })}
        </div>
      </div>
    </AppModal>
  );
}
