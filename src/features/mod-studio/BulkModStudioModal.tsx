import { useEffect, useRef, useState } from 'react';
import { CheckCircle2, Loader2, Sparkles, XCircle } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { commands } from '@/shared/api/tauri/bindings';
import type {
  GlossyPreset,
  GlossySkinParams,
  OutfitFinishPreset,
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
  isPresetLevel,
  LEVEL_DEFAULTS,
  LEVEL_LIST,
  OUTFIT_FINISH_LIST,
  WET_DEFAULTS,
  WET_PRESET_LIST,
  type GlossyFinish,
} from './components/studioConstants';
import { loadSavedRecipes, type StudioRecipePreset } from './components/presetStorage';
import type { RecolorParams, SkinTanUndertone, WetFxParams } from '@/shared/api/tauri/bindings.gen';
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
  const [skinTanAmount, setSkinTanAmount] = useState(0);
  const [outfitFinish, setOutfitFinish] = useState<OutfitFinishPreset>('off');
  const [wetPreset, setWetPreset] = useState<WetPreset>('off');
  const [recipes] = useState<StudioRecipePreset[]>(() => loadSavedRecipes());
  const [activeRecipeName, setActiveRecipeName] = useState<string | null>(null);
  const [skinContourAmount, setSkinContourAmount] = useState(0);
  const [skinTanUndertone, setSkinTanUndertone] = useState<SkinTanUndertone>('warm');
  const [wetFxOverride, setWetFxOverride] = useState<WetFxParams | null>(null);
  const [recolorOverride, setRecolorOverride] = useState<RecolorParams>(DEFAULT_RECOLOR);
  const [recolorLayersOverride, setRecolorLayersOverride] = useState<RecolorParams[]>([]);
  const [stockingTintHex, setStockingTintHex] = useState<string>(DEFAULT_STOCKING_TINT_HEX);
  const [stockingSheer, setStockingSheer] = useState(0);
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
  const isRestoreNormal =
    level === 'none' &&
    skinTanAmount === 0 &&
    skinContourAmount === 0 &&
    outfitFinish === 'off' &&
    stockingSheer === 0 &&
    wetPreset === 'off' &&
    recolorOverride.target === 'off' &&
    recolorLayersOverride.length === 0;

  const applyRecipe = (recipe: StudioRecipePreset) => {
    setActiveRecipeName(recipe.name);
    setLevel(recipe.level);
    setFinish(recipe.finish);
    setSkinTanAmount(recipe.skinTanAmount);
    setSkinContourAmount(recipe.skinContourAmount);
    setSkinTanUndertone(recipe.skinTanUndertone);
    setOutfitFinish(recipe.outfitFinish === 'stocking_sheen' ? 'off' : recipe.outfitFinish);
    setWetPreset(recipe.wetFx.preset);
    setWetFxOverride(recipe.wetFx);
    setRecolorOverride(recipe.recolor);
    setRecolorLayersOverride(
      recipe.recolorLayers && recipe.recolorLayers.length > 0
        ? recipe.recolorLayers
        : recipe.recolor.target !== 'off' && recipe.recolor.strength > 0
          ? [recipe.recolor]
          : [],
    );
    setStockingTintHex(recipe.stockingTintHex ?? DEFAULT_STOCKING_TINT_HEX);
    setStockingSheer(
      recipe.stockingSheer && recipe.stockingSheer > 0
        ? recipe.stockingSheer
        : recipe.outfitFinish === 'stocking_sheen'
          ? 55
          : 0,
    );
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
              const recommended = plan.entries.filter((e) => e.recommended).map((e) => e.rel_path);
              const selectedPaths =
                recommended.length > 0 ? recommended : plan.entries.map((e) => e.rel_path);
              const cfg =
                level !== 'none' && level !== 'custom' ? LEVEL_DEFAULTS[level] : { r: 0, gimiB: 0 };
              const params: GlossySkinParams = {
                preset: level,
                scope: 'auto_skin',
                preserve_shadows: true,
                grainy: finish === 'wet',
                red_intensity: cfg.r,
                blue_sharpness: cfg.gimiB,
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
                recolor: recolorOverride,
                recolor_layers: recolorLayersOverride,
                stocking_tint_hex: stockingSheer > 0 ? stockingTintHex : null,
                stocking_sheer: stockingSheer,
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
                      level: isPresetLevel(level) ? LEVEL_DEFAULTS[level].shortLabel : 'Custom',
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

        <div className="inline-flex flex-wrap items-center gap-0.5 rounded-lg bg-base-300/60 p-0.5">
          <button
            type="button"
            disabled={busy}
            className={`btn btn-xs ${level === 'none' ? 'btn-neutral shadow-sm' : 'btn-ghost'}`}
            onClick={() => setLevel('none')}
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
              onClick={() => setLevel(key)}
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
            setFinish,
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
          setWetPreset,
        )}

        {renderSegmentRow(
          t('glossy_skin.outfit_label'),
          OUTFIT_FINISH_LIST,
          outfitFinish,
          'btn-primary',
          (preset) => t(`glossy_skin.outfit_${preset}`),
          (preset) => {
            setActiveRecipeName(null);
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
