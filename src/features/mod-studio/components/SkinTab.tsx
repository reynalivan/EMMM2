import { Download, FolderInput, Loader2, RotateCcw } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type {
  BlackEdgeSuppression,
  GlossyPreset,
  GlossyPreviewPlan,
  GlossyScope,
  SkinHighlightTone,
  SkinTanUndertone,
} from '@/shared/api/tauri/bindings.gen';
import { buildOklchSphereGradient, SKIN_TAN_SWATCHES, tanPreviewRgb } from '../skinTanColor';
import {
  FINISH_LIST,
  LEVEL_DEFAULTS,
  LEVEL_LIST,
  type GlossyFinish,
  type PresetLevel,
} from './studioConstants';

interface SkinTabProps {
  plan: GlossyPreviewPlan | null;
  busy: boolean;
  isRestoreNormal: boolean;
  level: GlossyPreset;
  finish: GlossyFinish;
  sphereStrength: number;
  skinTanAmount: number;
  skinContourAmount: number;
  skinHighlightIntensity: number | null;
  skinHighlightTone: SkinHighlightTone;
  skinTanUndertone: SkinTanUndertone;
  autoSyncFace: boolean;
  preserveBlush: boolean;
  subtleFaceGloss: boolean;
  scope: GlossyScope;
  blackEdgeSuppression: BlackEdgeSuppression;
  downloadingFace: boolean;
  importingFace?: boolean;
  onSelectLevel: (level: PresetLevel) => void;
  onSetLevelOff: () => void;
  onSetFinish: (finish: GlossyFinish) => void;
  onSetSkinTanAmount: (value: number) => void;
  onSetSkinContourAmount: (value: number) => void;
  onSetSkinHighlightIntensity: (value: number | null) => void;
  onSetSkinHighlightTone: (value: SkinHighlightTone) => void;
  onSetSkinTanUndertone: (value: SkinTanUndertone) => void;
  onSetAutoSyncFace: (value: boolean) => void;
  onSetPreserveBlush: (value: boolean) => void;
  onSetSubtleFaceGloss: (value: boolean) => void;
  onSetScope: (value: GlossyScope) => void;
  onSetBlackEdgeSuppression: (value: BlackEdgeSuppression) => void;
  onDownloadFace: () => void;
  onImportFaceAuto?: () => void;
  onImportFaceFolder?: () => void;
  onResetTab: () => void;
}

export function SkinTab({
  plan,
  busy,
  isRestoreNormal,
  level,
  finish,
  sphereStrength,
  skinTanAmount,
  skinContourAmount,
  skinHighlightIntensity,
  skinHighlightTone,
  skinTanUndertone,
  autoSyncFace,
  preserveBlush,
  subtleFaceGloss,
  scope,
  blackEdgeSuppression,
  downloadingFace,
  importingFace = false,
  onSelectLevel,
  onSetLevelOff,
  onSetFinish,
  onSetSkinTanAmount,
  onSetSkinContourAmount,
  onSetSkinHighlightIntensity,
  onSetSkinHighlightTone,
  onSetSkinTanUndertone,
  onSetAutoSyncFace,
  onSetPreserveBlush,
  onSetSubtleFaceGloss,
  onSetScope,
  onSetBlackEdgeSuppression,
  onDownloadFace,
  onImportFaceAuto,
  onImportFaceFolder,
  onResetTab,
}: SkinTabProps) {
  const { t } = useTranslation('common');

  return (
    <>
      <div className="flex flex-col gap-4 rounded-2xl border border-base-content/10 bg-base-200/35 p-4 sm:p-5">
        <div className="flex items-center justify-between gap-3">
          <div className="flex items-center gap-3.5">
            <div
              aria-hidden="true"
              className="relative h-14 w-14 shrink-0 overflow-hidden rounded-full border border-white/15 shadow-lg transition-all duration-150"
              style={{
                backgroundImage: buildOklchSphereGradient(skinTanAmount, skinTanUndertone),
              }}
            >
              {level !== 'none' && finish === 'pores' && (
                <span
                  className="pointer-events-none absolute inset-0 rounded-full opacity-60"
                  style={{
                    backgroundImage:
                      'radial-gradient(rgba(58,30,22,0.45) 0.7px, transparent 0.9px)',
                    backgroundSize: '4px 4px',
                  }}
                />
              )}
              <span
                className="pointer-events-none absolute inset-0 rounded-full transition-opacity duration-200"
                style={{
                  opacity: sphereStrength * (finish === 'pores' ? 0.65 : 0.95),
                  backgroundImage:
                    'radial-gradient(circle at 34% 28%, rgba(255,255,255,0.85) 0%, rgba(255,255,255,0.32) 32%, rgba(255,255,255,0) 64%)',
                }}
              />
              <span
                className="pointer-events-none absolute rounded-full bg-white blur-[1px] transition-all duration-200"
                style={{
                  top: '18%',
                  left: '22%',
                  width: `${finish === 'wet' ? 12 : 16}px`,
                  height: `${finish === 'wet' ? 8 : 10}px`,
                  transform: 'rotate(-28deg)',
                  opacity:
                    sphereStrength === 0
                      ? 0
                      : Math.min(
                          1,
                          sphereStrength *
                            (finish === 'wet' ? 1.15 : finish === 'pores' ? 0.45 : 0.85),
                        ),
                }}
              />
            </div>
            <div className="flex flex-col gap-0.5">
              <span className="text-[13px] font-semibold">{t('glossy_skin.tab_skin')}</span>
            </div>
          </div>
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

        <div className="flex min-w-0 flex-1 flex-col gap-4">
          <div className="flex flex-col gap-2">
            <span className="text-xs font-medium opacity-75">{t('glossy_skin.glossy_label')}</span>
            <div className="grid grid-cols-6 gap-1 rounded-xl bg-base-300/60 p-1">
              <button
                type="button"
                disabled={busy}
                className={`btn btn-sm h-8 min-h-8 px-2 text-xs ${level === 'none' ? 'btn-neutral shadow-sm' : 'btn-ghost'}`}
                onClick={onSetLevelOff}
              >
                {t('glossy_skin.levels.off')}
              </button>
              {LEVEL_LIST.map((key) => (
                <button
                  key={key}
                  type="button"
                  disabled={busy}
                  title={t(`glossy_skin.levels.${LEVEL_DEFAULTS[key].i18nKey}`)}
                  className={`btn btn-sm h-8 min-h-8 px-2 text-xs ${level === key ? 'btn-primary shadow-sm' : 'btn-ghost'}`}
                  onClick={() => onSelectLevel(key)}
                >
                  {LEVEL_DEFAULTS[key].shortLabel}
                </button>
              ))}
            </div>
          </div>

          {level !== 'none' && (
            <div className="flex flex-col gap-2">
              <span className="text-xs font-medium opacity-75">{t('glossy_skin.finish')}</span>
              <div className="inline-grid grid-cols-3 gap-1 rounded-xl bg-base-300/50 p-1">
                {FINISH_LIST.map((item) => (
                  <button
                    key={item}
                    type="button"
                    disabled={busy}
                    className={`btn btn-sm h-8 min-h-8 text-xs ${finish === item ? 'btn-secondary shadow-sm' : 'btn-ghost'}`}
                    onClick={() => onSetFinish(item)}
                  >
                    {t(`glossy_skin.finish_${item}`)}
                  </button>
                ))}
              </div>
            </div>
          )}

          <div className="flex flex-col gap-2.5 border-t border-base-content/10 pt-3.5">
            <div className="flex items-center justify-between text-xs">
              <span className="font-medium opacity-75">{t('glossy_skin.skin_tan')}</span>
              <span className="font-mono font-semibold">
                {skinTanAmount > 0 ? `+${skinTanAmount}%` : `${skinTanAmount}%`}
              </span>
            </div>
            <div className="flex flex-wrap items-center gap-1.5">
              {SKIN_TAN_SWATCHES.map((swatch) => {
                const active = skinTanAmount === swatch.pct;
                return (
                  <button
                    key={swatch.id}
                    type="button"
                    disabled={busy}
                    title={`${t(`glossy_skin.${swatch.labelKey}`)} (${swatch.pct > 0 ? `+${swatch.pct}` : swatch.pct}%)`}
                    className={`btn btn-xs h-7 min-h-7 gap-1.5 rounded-lg px-2.5 text-[11px] ${
                      active ? 'btn-accent shadow-sm' : 'btn-ghost border border-base-content/10'
                    }`}
                    onClick={() => onSetSkinTanAmount(swatch.pct)}
                  >
                    <span
                      aria-hidden="true"
                      className="h-3 w-3 rounded-full border border-black/20"
                      style={{
                        backgroundColor: tanPreviewRgb(
                          [238, 200, 176],
                          swatch.pct,
                          skinTanUndertone,
                        ),
                      }}
                    />
                    <span>{t(`glossy_skin.${swatch.labelKey}`)}</span>
                  </button>
                );
              })}
            </div>
            <div className="relative flex flex-col gap-1">
              <input
                type="range"
                min={-100}
                max={100}
                step={5}
                value={skinTanAmount}
                disabled={busy}
                aria-label={t('glossy_skin.skin_tan')}
                className="range range-accent range-sm"
                onDoubleClick={() => onSetSkinTanAmount(0)}
                onChange={(e) => onSetSkinTanAmount(Number(e.target.value))}
              />
              <div
                aria-hidden="true"
                className="relative h-1.5 w-full rounded-full border border-black/10"
                style={{
                  backgroundImage: `linear-gradient(90deg, ${tanPreviewRgb([238, 200, 176], -90, skinTanUndertone)} 0%, ${tanPreviewRgb([238, 200, 176], 0, skinTanUndertone)} 50%, ${tanPreviewRgb([238, 200, 176], 55, skinTanUndertone)} 78%, ${tanPreviewRgb([238, 200, 176], 100, skinTanUndertone)} 100%)`,
                }}
              >
                <span className="absolute top-1/2 left-1/2 h-3 w-0.5 -translate-x-1/2 -translate-y-1/2 rounded-full bg-base-content/70" />
              </div>
            </div>
          </div>

          <label className="flex flex-col gap-2 text-xs">
            <div className="flex items-center justify-between">
              <span className="font-medium opacity-75">{t('glossy_skin.skin_contour')}</span>
              <span className="font-mono font-semibold">{`${skinContourAmount}%`}</span>
            </div>
            <input
              type="range"
              min={0}
              max={100}
              step={5}
              value={skinContourAmount}
              disabled={busy}
              aria-label={t('glossy_skin.skin_contour')}
              className="range range-secondary range-sm w-full"
              onDoubleClick={() => onSetSkinContourAmount(0)}
              onChange={(e) => onSetSkinContourAmount(Number(e.target.value))}
            />
          </label>

          <div className="flex flex-col gap-2">
            <label className="flex flex-col gap-2 text-xs">
              <div className="flex items-center justify-between">
                <span className="font-medium opacity-75">{t('glossy_skin.skin_highlight')}</span>
                <span className="font-mono font-semibold">
                  {skinHighlightIntensity === null
                    ? t('glossy_skin.skin_highlight_auto')
                    : `${skinHighlightIntensity}%`}
                </span>
              </div>
              <input
                type="range"
                min={0}
                max={100}
                step={5}
                value={skinHighlightIntensity ?? 0}
                disabled={busy}
                aria-label={t('glossy_skin.skin_highlight')}
                className="range range-primary range-sm w-full"
                onDoubleClick={() => onSetSkinHighlightIntensity(null)}
                onChange={(e) => {
                  const val = Number(e.target.value);
                  onSetSkinHighlightIntensity(val === 0 ? null : val);
                }}
              />
            </label>
            {(level !== 'none' || skinTanAmount !== 0 || (skinHighlightIntensity ?? 0) > 0) && (
              <div className="grid grid-cols-4 gap-1 rounded-xl bg-base-300/50 p-1">
                {(['auto', 'warm_gold', 'neutral', 'crisp_wet'] as const).map((tone) => (
                  <button
                    key={tone}
                    type="button"
                    disabled={busy}
                    className={`btn btn-xs h-7 min-h-7 px-1.5 text-[11px] ${
                      skinHighlightTone === tone ? 'btn-primary shadow-sm' : 'btn-ghost'
                    }`}
                    onClick={() => onSetSkinHighlightTone(tone)}
                  >
                    {t(`glossy_skin.skin_highlight_tone_${tone}`)}
                  </button>
                ))}
              </div>
            )}
          </div>

          {skinTanAmount !== 0 && (
            <div className="flex items-center gap-3 pt-1">
              <span className="shrink-0 text-xs font-medium opacity-70">
                {t('glossy_skin.undertone')}
              </span>
              <div className="inline-flex flex-1 items-center gap-1 rounded-xl bg-base-300/50 p-1">
                {(['warm', 'neutral', 'cool'] as const).map((ut) => (
                  <button
                    key={ut}
                    type="button"
                    disabled={busy}
                    className={`btn btn-sm h-7 min-h-7 flex-1 text-xs ${
                      skinTanUndertone === ut ? 'btn-accent shadow-sm' : 'btn-ghost'
                    }`}
                    onClick={() => onSetSkinTanUndertone(ut)}
                  >
                    {t(`glossy_skin.undertone_${ut}`)}
                  </button>
                ))}
              </div>
            </div>
          )}

          {plan && !plan.has_own_face_diffuse && (
            <div className="flex flex-col gap-2 rounded-xl border border-accent/25 bg-base-300/35 px-2.5 py-2 text-[11px]">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <span className="opacity-75">
                  {plan.auto_face_available
                    ? t('glossy_skin.auto_sync_face_found', {
                        source: plan.auto_face_source ?? 'Base Assets',
                      })
                    : t('glossy_skin.auto_sync_face_missing')}
                </span>
                <div className="flex flex-wrap items-center gap-1.5">
                  <button
                    type="button"
                    className="btn btn-accent btn-xs gap-1"
                    disabled={downloadingFace || importingFace || busy}
                    onClick={onDownloadFace}
                  >
                    {downloadingFace ? (
                      <Loader2 size={11} className="animate-spin" aria-hidden="true" />
                    ) : (
                      <Download size={11} aria-hidden="true" />
                    )}
                    {downloadingFace
                      ? t('glossy_skin.downloading_face')
                      : t('glossy_skin.download_face')}
                  </button>
                  {onImportFaceFolder && (
                    <button
                      type="button"
                      className="btn btn-outline btn-xs gap-1"
                      disabled={downloadingFace || importingFace || busy}
                      onClick={onImportFaceFolder}
                    >
                      {importingFace ? (
                        <Loader2 size={11} className="animate-spin" aria-hidden="true" />
                      ) : (
                        <FolderInput size={11} aria-hidden="true" />
                      )}
                      {t('preview:studio3d.import_face')}
                    </button>
                  )}
                  {onImportFaceAuto && (
                    <button
                      type="button"
                      className="btn btn-ghost btn-xs border border-base-content/15"
                      disabled={downloadingFace || importingFace || busy}
                      onClick={onImportFaceAuto}
                    >
                      {t('preview:studio3d.import_face_dialog.opt_auto_btn')}
                    </button>
                  )}
                </div>
              </div>
              {plan.auto_face_available && (
                <label className="flex cursor-pointer items-center gap-2">
                  <input
                    type="checkbox"
                    className="checkbox checkbox-accent checkbox-xs"
                    checked={autoSyncFace}
                    disabled={busy}
                    onChange={(e) => onSetAutoSyncFace(e.target.checked)}
                  />
                  <span>{t('glossy_skin.auto_sync_face')}</span>
                </label>
              )}
            </div>
          )}
          {plan?.face_hash_conflicts && plan.face_hash_conflicts.length > 0 && (
            <div
              className="rounded-lg border border-info/25 bg-info/10 px-2.5 py-1 text-[10px] text-info"
              title={plan.face_hash_conflicts.join('\n')}
            >
              {t('glossy_skin.face_conflict_guarded', {
                count: plan.face_hash_conflicts.length,
                first: plan.face_hash_conflicts[0],
              })}
            </div>
          )}
        </div>
      </div>

      {!isRestoreNormal && (
        <details className="rounded-2xl border border-base-content/10 bg-base-200/25">
          <summary className="cursor-pointer select-none px-4 py-3 text-xs font-medium opacity-75 hover:opacity-100">
            {t('glossy_skin.advanced_options')}
          </summary>
          <div className="flex flex-wrap items-center gap-x-5 gap-y-3 border-t border-base-content/10 px-4 py-3.5">
            <label className="flex items-center gap-1.5 text-[11px]">
              <span className="opacity-70">{t('glossy_skin.scope')}:</span>
              <select
                className="select select-bordered select-xs"
                value={scope}
                disabled={busy}
                onChange={(e) => onSetScope(e.target.value as GlossyScope)}
              >
                <option value="auto_skin">{t('glossy_skin.scope_auto_skin')}</option>
                <option value="whole_texture">{t('glossy_skin.scope_whole_texture')}</option>
              </select>
            </label>
            {level !== 'none' && (
              <label className="flex items-center gap-1.5 text-[11px]">
                <span className="opacity-70">{t('glossy_skin.black_edge_label')}:</span>
                <select
                  className="select select-bordered select-xs"
                  value={blackEdgeSuppression}
                  disabled={busy}
                  onChange={(e) =>
                    onSetBlackEdgeSuppression(e.target.value as BlackEdgeSuppression)
                  }
                >
                  <option value="auto_high">{t('glossy_skin.black_edge_auto')}</option>
                  <option value="always">{t('glossy_skin.black_edge_always')}</option>
                  <option value="off">{t('glossy_skin.black_edge_off')}</option>
                </select>
              </label>
            )}
            {skinTanAmount !== 0 && (
              <label className="flex cursor-pointer items-center gap-1.5 text-[11px]">
                <input
                  type="checkbox"
                  className="checkbox checkbox-accent checkbox-xs"
                  checked={preserveBlush}
                  disabled={busy}
                  onChange={(e) => onSetPreserveBlush(e.target.checked)}
                />
                <span className="opacity-80">{t('glossy_skin.preserve_blush')}</span>
              </label>
            )}
            {level !== 'none' && (
              <label className="flex cursor-pointer items-center gap-1.5 text-[11px]">
                <input
                  type="checkbox"
                  className="checkbox checkbox-primary checkbox-xs"
                  checked={subtleFaceGloss}
                  disabled={busy}
                  onChange={(e) => onSetSubtleFaceGloss(e.target.checked)}
                />
                <span className="opacity-80">{t('glossy_skin.subtle_face_gloss')}</span>
              </label>
            )}
          </div>
        </details>
      )}
    </>
  );
}
