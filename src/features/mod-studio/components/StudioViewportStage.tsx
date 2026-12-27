import { memo, type MouseEvent } from 'react';
import { Columns2, Crosshair, Eye, Loader2, ShieldOff, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { GlossyPreviewPlan, GlossyTargetEntry } from '@/shared/api/tauri/bindings.gen';
import {
  LiveMod3dViewport,
  resolveGameShaderProfileId,
  type LightingPresetId,
  type MeshGeometryOverride,
  type Mod3dLightingConfig,
  type Mod3dPickedMesh,
  type WebGpuViewportHandle,
} from '@/features/mod-3d-viewer/@x/mod-studio';
import type { StudioTab } from './studioConstants';

interface StudioViewportStageProps {
  gameId: string;
  folderPath: string;
  folderName: string;
  plan: GlossyPreviewPlan | null;
  activeViewport: '3d' | string;
  show3dPreview: boolean;
  live3dConfig: Mod3dLightingConfig;
  isRestoreNormal: boolean;
  previewLightMaps: Record<string, string> | null;
  meshGeometryOverrides: Record<string, MeshGeometryOverride> | null;
  previewToggleVars: Record<string, number> | null;
  jiggleIntensity: number;
  inspectMode: boolean;
  compareOriginal: boolean;
  downloadingFace: boolean;
  previewLoading: boolean;
  bodyPreviewLoading: boolean;
  activeMediaEntry: GlossyTargetEntry | null;
  mediaPreviewSrc: string | null | undefined;
  mediaTransformedUrl: string | undefined;
  canCompareMedia: boolean;
  showCompare: boolean;
  showingMediaCompare: boolean;
  splitPct: number;
  activeTab: StudioTab;
  uvPickBusy: boolean;
  onToggleInspectMode: () => void;
  onPickMesh: (hit: Mod3dPickedMesh) => void;
  onToggleCompareOriginal: () => void;
  onLightingPresetChange: (preset: LightingPresetId) => void;
  onDownloadFace: () => Promise<boolean>;
  onViewportHandle: (handle: WebGpuViewportHandle | null) => void;
  onToggleShowCompare: () => void;
  onPickUv: (event: MouseEvent<HTMLImageElement>) => void;
  onChangeSplitPct: (pct: number) => void;
  pickedInspectHit?: Mod3dPickedMesh | null;
  onInspectSelectUv?: (hit: Mod3dPickedMesh) => void;
  onInspectExcludeUv?: (hit: Mod3dPickedMesh) => void;
  onInspectOpenTexture?: (hit: Mod3dPickedMesh) => void;
  onDismissInspectHit?: () => void;
}

export const StudioViewportStage = memo(function StudioViewportStage({
  gameId,
  folderPath,
  folderName,
  plan,
  activeViewport,
  show3dPreview,
  live3dConfig,
  isRestoreNormal,
  previewLightMaps,
  meshGeometryOverrides,
  previewToggleVars,
  jiggleIntensity,
  inspectMode,
  compareOriginal,
  downloadingFace,
  previewLoading,
  bodyPreviewLoading,
  activeMediaEntry,
  mediaPreviewSrc,
  mediaTransformedUrl,
  canCompareMedia,
  showCompare,
  showingMediaCompare,
  splitPct,
  activeTab,
  uvPickBusy,
  onToggleInspectMode,
  onPickMesh,
  onToggleCompareOriginal,
  onLightingPresetChange,
  onDownloadFace,
  onViewportHandle,
  onToggleShowCompare,
  onPickUv,
  onChangeSplitPct,
  pickedInspectHit = null,
  onInspectSelectUv,
  onInspectExcludeUv,
  onInspectOpenTexture,
  onDismissInspectHit,
}: StudioViewportStageProps) {
  const { t } = useTranslation('common');

  if (activeViewport === '3d' && show3dPreview && plan) {
    return (
      <>
        <LiveMod3dViewport
          gameId={gameId}
          folderPath={folderPath}
          title={folderName}
          thumbnailPath={null}
          profileId={resolveGameShaderProfileId(plan.game_type)}
          config={live3dConfig}
          qualityTier="studio"
          maxTextureDim={2048}
          lightMapOverrides={isRestoreNormal && !plan.has_any_backup ? null : previewLightMaps}
          meshGeometryOverrides={meshGeometryOverrides}
          overrideToggleVars={previewToggleVars}
          jiggleIntensity={jiggleIntensity}
          showControls
          inspectMode={inspectMode}
          onToggleInspectMode={onToggleInspectMode}
          onPickMesh={onPickMesh}
          compareOriginal={compareOriginal}
          onToggleCompareOriginal={onToggleCompareOriginal}
          onLightingPresetChange={onLightingPresetChange}
          onDownloadFace={onDownloadFace}
          downloadingFace={downloadingFace}
          onViewportHandle={onViewportHandle}
          className="h-full w-full"
        />
        {(previewLoading || bodyPreviewLoading) && (
          <div className="badge badge-neutral badge-sm absolute top-14 right-3 gap-1.5 px-3 py-2.5 opacity-95 shadow">
            <Loader2 size={12} className="animate-spin" aria-hidden="true" />
            {t('glossy_skin.scanning')}
          </div>
        )}
        {inspectMode && pickedInspectHit && (
          <div className="absolute bottom-14 left-1/2 z-20 flex max-w-[92%] -translate-x-1/2 flex-wrap items-center gap-1.5 rounded-xl border border-base-content/15 bg-base-100/95 px-3 py-2 text-xs shadow-lg backdrop-blur">
            <span className="max-w-[160px] truncate font-semibold">
              {pickedInspectHit.label || pickedInspectHit.id}
            </span>
            {pickedInspectHit.uv && onInspectSelectUv && (
              <button
                type="button"
                className="btn btn-primary btn-xs h-6 min-h-6 gap-1 px-2"
                onClick={() => onInspectSelectUv(pickedInspectHit)}
              >
                <Crosshair size={11} aria-hidden="true" />
                <span>{t('glossy_skin.inspect_action_select_uv')}</span>
              </button>
            )}
            {pickedInspectHit.uv && onInspectExcludeUv && (
              <button
                type="button"
                className="btn btn-warning btn-outline btn-xs h-6 min-h-6 gap-1 px-2"
                onClick={() => onInspectExcludeUv(pickedInspectHit)}
              >
                <ShieldOff size={11} aria-hidden="true" />
                <span>{t('glossy_skin.inspect_action_exclude_uv')}</span>
              </button>
            )}
            {(pickedInspectHit.diffuseRelPath || pickedInspectHit.lightMapRelPath) &&
              onInspectOpenTexture && (
                <button
                  type="button"
                  className="btn btn-ghost btn-xs h-6 min-h-6 gap-1 px-2"
                  onClick={() => onInspectOpenTexture(pickedInspectHit)}
                >
                  <Eye size={11} aria-hidden="true" />
                  <span>{t('glossy_skin.inspect_action_open_texture')}</span>
                </button>
              )}
            {onDismissInspectHit && (
              <button
                type="button"
                className="btn btn-ghost btn-square btn-xs h-6 min-h-6 w-6"
                aria-label={t('glossy_skin.inspect_dismiss')}
                onClick={onDismissInspectHit}
              >
                <X size={12} aria-hidden="true" />
              </button>
            )}
          </div>
        )}
      </>
    );
  }

  if (activeMediaEntry && mediaPreviewSrc) {
    return (
      <div className="flex h-full w-full flex-col items-center justify-center gap-2.5 p-4">
        <div className="flex w-full items-center justify-between gap-2 text-xs">
          <span className="truncate font-semibold">{activeMediaEntry.rel_path}</span>
          {canCompareMedia && Boolean(mediaTransformedUrl) && (
            <button
              type="button"
              className={`btn btn-xs gap-1 ${
                showCompare ? 'btn-primary' : 'btn-ghost border border-base-content/15'
              }`}
              onClick={onToggleShowCompare}
            >
              <Columns2 size={12} aria-hidden="true" />
              {t('glossy_skin.compare_before_after')}
            </button>
          )}
        </div>
        <div className="relative min-h-0 w-full flex-1 overflow-hidden rounded-2xl border border-base-content/15 bg-base-300/40">
          <img
            src={
              showingMediaCompare && activeMediaEntry.mask_preview_data_url
                ? activeMediaEntry.mask_preview_data_url
                : mediaPreviewSrc
            }
            alt={activeMediaEntry.rel_path}
            className={`absolute inset-0 h-full w-full object-contain ${
              activeTab === 'recolor' ? 'cursor-crosshair' : ''
            }`}
            onClick={activeTab === 'recolor' ? onPickUv : undefined}
          />
          {showingMediaCompare && mediaTransformedUrl && (
            <>
              <img
                src={mediaTransformedUrl}
                alt={t('glossy_skin.compare_after')}
                className="pointer-events-none absolute inset-0 h-full w-full object-contain"
                style={{ clipPath: `inset(0 ${100 - splitPct}% 0 0)` }}
              />
              <span
                aria-hidden="true"
                className="pointer-events-none absolute top-0 bottom-0 w-0.5 bg-primary shadow"
                style={{ left: `${splitPct}%` }}
              />
            </>
          )}
          {uvPickBusy && (
            <div className="absolute inset-0 flex items-center justify-center bg-base-100/50">
              <Loader2 size={20} className="animate-spin" aria-hidden="true" />
            </div>
          )}
        </div>
        {showingMediaCompare ? (
          <input
            type="range"
            min={0}
            max={100}
            value={splitPct}
            aria-label={t('glossy_skin.compare_before_after')}
            className="range range-primary range-xs w-full max-w-md"
            onChange={(e) => onChangeSplitPct(Number(e.target.value))}
          />
        ) : (
          <span className="text-[11px] opacity-65">
            {activeTab === 'recolor'
              ? t('glossy_skin.uv_pick_hint')
              : t('glossy_skin.mask_preview_legend')}
          </span>
        )}
      </div>
    );
  }

  return (
    <div className="flex h-full items-center justify-center text-xs opacity-60">
      {t('glossy_skin.empty_scan')}
    </div>
  );
});
