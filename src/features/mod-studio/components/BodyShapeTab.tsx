import { Loader2, RotateCcw, Sparkles } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { BodyShapeParams, BodyShapePreviewPlan } from '@/shared/api/tauri/bindings.gen';
import { BODY_SHAPE_PRESETS, type BodyShapePresetDef } from '../hooks/useBodyShapeController';

interface BodyShapeTabProps {
  plan: BodyShapePreviewPlan | null;
  loading: boolean;
  busy: boolean;
  params: BodyShapeParams;
  selectedPaths: Set<string>;
  isNeutral: boolean;
  editingSavedVariant?: boolean;
  onChangeParams: (updater: (prev: BodyShapeParams) => BodyShapeParams) => void;
  onApplyPreset: (preset: BodyShapePresetDef) => void;
  onReset: () => void;
  onTogglePath: (relPath: string) => void;
  onTestJiggle?: () => void;
  onApply: () => void;
  onRevert: () => void;
}

const SLIDER_SPECS: {
  key: 'chest' | 'waist_belly' | 'hips' | 'thighs';
  labelKey: string;
  min: number;
  max: number;
}[] = [
  { key: 'chest', labelKey: 'glossy_skin.body_chest', min: -30, max: 60 },
  { key: 'waist_belly', labelKey: 'glossy_skin.body_waist_belly', min: -35, max: 45 },
  { key: 'hips', labelKey: 'glossy_skin.body_hips', min: -25, max: 60 },
  { key: 'thighs', labelKey: 'glossy_skin.body_thighs', min: -25, max: 60 },
];

export function BodyShapeTab({
  plan,
  loading,
  busy,
  params,
  selectedPaths,
  isNeutral,
  editingSavedVariant = false,
  onChangeParams,
  onApplyPreset,
  onReset,
  onTogglePath,
  onTestJiggle,
  onApply,
  onRevert,
}: BodyShapeTabProps) {
  const { t } = useTranslation('common');

  if (loading && !plan) {
    return (
      <div className="flex items-center justify-center gap-2 rounded-xl border border-base-content/10 bg-base-200/30 py-8 text-xs opacity-70">
        <Loader2 size={14} className="animate-spin" aria-hidden="true" />
        {t('glossy_skin.body_scanning')}
      </div>
    );
  }

  if (plan && !plan.supported) {
    return (
      <div className="rounded-xl border border-warning/30 bg-warning/10 p-3.5 text-xs">
        {plan.unsupported_reason ?? t('glossy_skin.body_unsupported')}
      </div>
    );
  }

  if (plan && plan.entries.length === 0) {
    return (
      <div className="rounded-xl border border-base-content/10 bg-base-200/30 p-4 text-center text-xs opacity-70">
        {t('glossy_skin.body_empty')}
      </div>
    );
  }

  const primaryEntry =
    plan?.entries.find((e) => selectedPaths.has(e.rel_path)) ?? plan?.entries[0] ?? null;
  const regions = primaryEntry?.regions;

  return (
    <div className="flex flex-col gap-4">
      {/* Friendly Auto-Rig Status Strip */}
      {regions && (
        <div className="flex flex-wrap items-center justify-between gap-2 rounded-2xl border border-base-content/10 bg-base-200/30 px-4 py-2.5 text-xs">
          <div className="flex items-center gap-2.5">
            <span
              className={`badge badge-sm ${
                regions.detected_mode === 'bone_guided'
                  ? 'badge-success badge-outline'
                  : 'badge-warning badge-outline'
              }`}
            >
              {regions.detected_mode === 'bone_guided'
                ? t('glossy_skin.body_mode_bone')
                : t('glossy_skin.body_mode_spatial')}
            </span>
            <span className="text-[11px] opacity-75">{t('glossy_skin.auto_rig_ready')}</span>
          </div>
        </div>
      )}

      {/* Presets & 4 Main Sliders */}
      <div className="flex flex-col gap-4 rounded-2xl border border-base-content/10 bg-base-200/35 p-4 sm:p-5">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex flex-wrap items-center gap-1.5">
            {BODY_SHAPE_PRESETS.map((preset) => (
              <button
                key={preset.id}
                type="button"
                disabled={busy}
                className="btn btn-ghost btn-sm h-7 min-h-7 rounded-xl border border-base-content/10 px-3 text-xs hover:btn-accent"
                onClick={() => onApplyPreset(preset)}
              >
                {t(`glossy_skin.body_preset_${preset.id}`)}
              </button>
            ))}
          </div>
          <button
            type="button"
            className="btn btn-ghost btn-sm gap-1.5 opacity-75 hover:opacity-100"
            disabled={busy || isNeutral}
            onClick={onReset}
          >
            <RotateCcw size={13} aria-hidden="true" />
            <span className="text-xs">{t('glossy_skin.reset_tab')}</span>
          </button>
        </div>

        <div className="flex flex-col gap-3.5 pt-1">
          {SLIDER_SPECS.map((spec) => {
            const isChest = spec.key === 'chest';
            const chestMult =
              params.chest_multiplier === 4
                ? 4
                : params.chest_multiplier === 2 || params.extreme_mode
                  ? 2
                  : 1;
            const multActive = isChest && chestMult > 1;
            const effMax = multActive ? 120 : spec.max;
            const rawVal = params[spec.key] ?? 0;
            const val = Math.min(effMax, rawVal);
            const zeroPct = ((0 - spec.min) / (effMax - spec.min)) * 100;
            return (
              <label key={spec.key} className="flex flex-col gap-1.5 text-xs">
                <div className="flex items-center justify-between gap-2">
                  <span className="font-medium opacity-80">{t(spec.labelKey)}</span>
                  <div className="flex items-center gap-2">
                    {multActive && (
                      <span
                        className={`badge badge-xs font-mono ${chestMult === 4 ? 'badge-error' : 'badge-warning'}`}
                      >
                        {`${chestMult}×`}
                      </span>
                    )}
                    <span
                      className={`font-mono font-semibold ${
                        val !== 0
                          ? multActive
                            ? chestMult === 4
                              ? 'text-error'
                              : 'text-warning'
                            : 'text-accent'
                          : 'opacity-70'
                      }`}
                    >
                      {val > 0 ? `+${val}%` : `${val}%`}
                    </span>
                  </div>
                </div>
                <div className="relative flex flex-col">
                  <input
                    type="range"
                    min={spec.min}
                    max={effMax}
                    step={1}
                    value={val}
                    disabled={busy}
                    aria-label={t(spec.labelKey)}
                    className={`range range-sm w-full ${
                      multActive
                        ? chestMult === 4
                          ? 'range-error'
                          : 'range-warning'
                        : 'range-accent'
                    }`}
                    onDoubleClick={() => onChangeParams((prev) => ({ ...prev, [spec.key]: 0 }))}
                    onChange={(e) =>
                      onChangeParams((prev) => ({ ...prev, [spec.key]: Number(e.target.value) }))
                    }
                  />
                  <span
                    aria-hidden="true"
                    className="pointer-events-none absolute top-full mt-0.5 h-1.5 w-0.5 -translate-x-1/2 rounded-full bg-base-content/35"
                    style={{ left: `${zeroPct}%` }}
                  />
                </div>
              </label>
            );
          })}
          <div className="mt-1 flex flex-wrap items-center justify-between gap-2 rounded-xl border border-warning/25 bg-warning/8 px-3 py-2 text-[11px]">
            <div className="flex flex-col">
              <span className="font-medium">{t('glossy_skin.body_extreme_mode')}</span>
              <span className="text-[10px] opacity-65">{t('glossy_skin.body_extreme_hint')}</span>
            </div>
            <div className="inline-flex items-center gap-1 rounded-lg bg-base-300/60 p-0.5">
              {([1, 2, 4] as const).map((mult) => {
                const cur =
                  params.chest_multiplier === 4
                    ? 4
                    : params.chest_multiplier === 2 || params.extreme_mode
                      ? 2
                      : 1;
                const active = cur === mult;
                return (
                  <button
                    key={mult}
                    type="button"
                    disabled={busy}
                    aria-pressed={active}
                    className={`btn btn-xs h-6 min-h-6 px-2.5 font-mono ${
                      active
                        ? mult === 4
                          ? 'btn-error shadow-sm'
                          : mult === 2
                            ? 'btn-warning shadow-sm'
                            : 'btn-accent shadow-sm'
                        : 'btn-ghost'
                    }`}
                    onClick={() =>
                      onChangeParams((prev) => ({
                        ...prev,
                        chest_multiplier: mult,
                        extreme_mode: mult > 1,
                        chest: mult > 1 ? prev.chest : Math.min(60, prev.chest ?? 0),
                      }))
                    }
                  >
                    {`${mult}×`}
                  </button>
                );
              })}
            </div>
          </div>

          <div className="flex flex-col gap-2 rounded-xl border border-accent/25 bg-accent/5 px-3 py-2.5 text-xs">
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <span className="font-medium">{t('glossy_skin.body_chest_jiggle')}</span>
                {(params.chest_jiggle ?? 0) > 0 && onTestJiggle && (
                  <button
                    type="button"
                    className="btn btn-ghost btn-xs h-5 min-h-5 border border-accent/30 px-2 text-[10px] text-accent"
                    onClick={onTestJiggle}
                  >
                    {t('glossy_skin.body_test_bounce')}
                  </button>
                )}
              </div>
              <span
                className={`font-mono font-semibold ${
                  (params.chest_jiggle ?? 0) > 0 ? 'text-accent' : 'opacity-70'
                }`}
              >
                {`${params.chest_jiggle ?? 0}%`}
              </span>
            </div>
            <input
              type="range"
              min={0}
              max={100}
              step={1}
              value={params.chest_jiggle ?? 0}
              disabled={busy}
              aria-label={t('glossy_skin.body_chest_jiggle')}
              className="range range-accent range-sm w-full"
              onDoubleClick={() => onChangeParams((prev) => ({ ...prev, chest_jiggle: 0 }))}
              onChange={(e) => {
                const next = Number(e.target.value);
                onChangeParams((prev) => ({ ...prev, chest_jiggle: next }));
                if (next > 0) onTestJiggle?.();
              }}
            />
            <span className="text-[10px] opacity-65">
              {regions?.detected_mode === 'bone_guided' && (regions.chest_bones?.length ?? 0) > 0
                ? t('glossy_skin.body_chest_jiggle_bone_hint')
                : t('glossy_skin.body_chest_jiggle_preview_only')}
            </span>
          </div>
        </div>
      </div>

      {/* Collapsible Technical Options (Bone IDs, Normals, Mesh Files) */}
      <details className="rounded-2xl border border-base-content/10 bg-base-200/20">
        <summary className="cursor-pointer select-none px-4 py-3 text-xs font-medium opacity-75 hover:opacity-100">
          {t('glossy_skin.advanced_options')}
        </summary>
        <div className="flex flex-col gap-3 border-t border-base-content/10 p-4">
          <div className="flex flex-wrap items-center gap-4 text-[11px]">
            <label className="flex cursor-pointer items-center gap-1.5">
              <input
                type="checkbox"
                className="checkbox checkbox-accent checkbox-xs"
                checked={params.anti_clip_conform ?? true}
                disabled={busy}
                onChange={(e) =>
                  onChangeParams((prev) => ({ ...prev, anti_clip_conform: e.target.checked }))
                }
              />
              <span>{t('glossy_skin.body_anti_clip')}</span>
            </label>
            <label className="flex cursor-pointer items-center gap-1.5">
              <input
                type="checkbox"
                className="checkbox checkbox-accent checkbox-xs"
                checked={params.recompute_normals ?? true}
                disabled={busy}
                onChange={(e) =>
                  onChangeParams((prev) => ({ ...prev, recompute_normals: e.target.checked }))
                }
              />
              <span>{t('glossy_skin.body_recompute_normals')}</span>
            </label>
          </div>
          {regions && (
            <div className="flex flex-wrap items-center gap-2 text-[10px] opacity-70">
              {regions.chest_bones.length > 0 && (
                <span>
                  {t('glossy_skin.body_chest')}:{' '}
                  <span className="font-mono">{regions.chest_bones.join('/')}</span>
                </span>
              )}
              {regions.waist_bones.length > 0 && (
                <span>
                  · {t('glossy_skin.body_waist_short')}:{' '}
                  <span className="font-mono">{regions.waist_bones.join(',')}</span>
                </span>
              )}
              {regions.hips_bones.length > 0 && (
                <span>
                  · {t('glossy_skin.body_hips_short')}:{' '}
                  <span className="font-mono">{regions.hips_bones.join(',')}</span>
                </span>
              )}
              {regions.thigh_bones.length > 0 && (
                <span>
                  · {t('glossy_skin.body_thighs')}:{' '}
                  <span className="font-mono">{regions.thigh_bones.join('/')}</span>
                </span>
              )}
            </div>
          )}
          {plan && (
            <div className="max-h-36 divide-y divide-base-content/10 overflow-y-auto rounded-lg border border-base-content/10 bg-base-100/50">
              {plan.entries.map((entry) => (
                <label
                  key={entry.rel_path}
                  className="flex cursor-pointer items-center justify-between gap-2 px-3 py-1.5 hover:bg-base-200/40"
                >
                  <div className="flex min-w-0 items-center gap-2">
                    <input
                      type="checkbox"
                      className="checkbox checkbox-accent checkbox-xs shrink-0"
                      checked={selectedPaths.has(entry.rel_path)}
                      disabled={busy}
                      onChange={() => onTogglePath(entry.rel_path)}
                    />
                    <span className="truncate font-medium" title={entry.rel_path}>
                      {entry.rel_path}
                    </span>
                  </div>
                  <div className="flex shrink-0 items-center gap-1.5 text-[10px] opacity-70">
                    <span className="font-mono">{entry.vertex_count.toLocaleString()}v</span>
                    {entry.has_backup && (
                      <span className="badge badge-info badge-outline badge-xs">
                        {t('glossy_skin.backup_active')}
                      </span>
                    )}
                  </div>
                </label>
              ))}
            </div>
          )}
        </div>
      </details>

      {/* Independent Mesh Apply / Revert Row (hidden while editing an isolated saved variant) */}
      {!editingSavedVariant && (
        <div className="flex flex-wrap items-center justify-end gap-2 rounded-xl border border-base-content/10 bg-base-200/25 px-3 py-2">
          <div className="flex items-center gap-2">
            {plan?.has_any_backup && (
              <button
                type="button"
                className="btn btn-ghost btn-xs gap-1 text-error"
                disabled={busy}
                onClick={onRevert}
              >
                <RotateCcw size={11} aria-hidden="true" />
                {t('glossy_skin.body_restore_mesh')}
              </button>
            )}
            <button
              type="button"
              className="btn btn-accent btn-xs gap-1"
              disabled={busy || (isNeutral ? !plan?.has_any_backup : selectedPaths.size === 0)}
              onClick={onApply}
            >
              {busy ? (
                <Loader2 size={11} className="animate-spin" aria-hidden="true" />
              ) : (
                <Sparkles size={11} aria-hidden="true" />
              )}
              {isNeutral
                ? t('glossy_skin.body_restore_mesh')
                : t('glossy_skin.body_apply', { count: selectedPaths.size })}
            </button>
          </div>
        </div>
      )}
    </div>
  );
}
