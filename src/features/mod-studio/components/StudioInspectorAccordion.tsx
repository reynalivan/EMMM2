import { useMemo } from 'react';
import { open as openDialog } from '@tauri-apps/plugin-dialog';
import type {
  BodyShapeParams,
  GlossyPreviewPlan,
  StudioVariantEntry,
} from '@/shared/api/tauri/bindings.gen';
import type { WebGpuViewportHandle } from '@/features/mod-3d-viewer/@x/mod-studio';
import type { useBodyShapeController, BodyShapePresetDef } from '../hooks/useBodyShapeController';
import type { useMaterialStudioController } from '../hooks/useMaterialStudioController';
import type { useModDoctorController } from '../hooks/useModDoctorController';
import type { usePartsKeysController } from '../hooks/usePartsKeysController';
import {
  formatSkinSummary,
  getActiveRecolorLayers,
  type StudioTranslator,
} from '../lib/studioDomain';
import { BodyShapeTab } from './BodyShapeTab';
import { FixToolsTab } from './FixToolsTab';
import { LooksTab } from './LooksTab';
import { PartsKeysTab } from './PartsKeysTab';
import type { StudioRecipePreset } from './presetStorage';
import { RecolorTab } from './RecolorTab';
import { SkinTab } from './SkinTab';
import { StudioAccordion, type AccordionSectionItem } from './StudioAccordion';
import { ACCORDION_META } from './studioAccordionMeta';
import type { StudioTab } from './studioConstants';
import { WetClothTab } from './WetClothTab';

interface StudioInspectorAccordionProps {
  gameId: string;
  folderPath: string;
  folderName: string;
  plan: GlossyPreviewPlan | null;
  studio: ReturnType<typeof useMaterialStudioController>;
  bodyShape: ReturnType<typeof useBodyShapeController>;
  partsKeys: ReturnType<typeof usePartsKeysController>;
  modDoctor: ReturnType<typeof useModDoctorController>;
  activeRecipeId: string | null;
  activeSavedVariant: StudioVariantEntry | null;
  activeEntryHasPairedDiffuse: boolean;
  viewportHandleRef: React.RefObject<WebGpuViewportHandle | null>;
  t: StudioTranslator;
  onSelectTab: (tab: StudioTab) => void;
  onPushUndo: () => void;
  onRecordBurst: (burstKey: string) => void;
  onMarkDirty: () => void;
  onMarkClean: () => void;
  onApplyRecipeWithBody: (recipe: StudioRecipePreset) => void;
  onSaveRecipeWithBody: (name: string) => void;
  onBodyParamsChange: (updater: (prev: BodyShapeParams) => BodyShapeParams) => void;
  onBodyPreset: (preset: BodyShapePresetDef) => void;
  onBodyReset: () => void;
  onRestoreAll: () => void;
  onAutoVariantMutated: () => void;
  onOpenMerger: () => void;
}

export function StudioInspectorAccordion({
  gameId,
  folderPath,
  folderName,
  plan,
  studio,
  bodyShape,
  partsKeys,
  modDoctor,
  activeRecipeId,
  activeSavedVariant,
  activeEntryHasPairedDiffuse,
  viewportHandleRef,
  t,
  onSelectTab,
  onPushUndo,
  onRecordBurst,
  onMarkDirty,
  onMarkClean,
  onApplyRecipeWithBody,
  onSaveRecipeWithBody,
  onBodyParamsChange,
  onBodyPreset,
  onBodyReset,
  onRestoreAll,
  onAutoVariantMutated,
  onOpenMerger,
}: StudioInspectorAccordionProps) {
  const activeColorSummary = useMemo(() => {
    const list = getActiveRecolorLayers(studio.recolorLayers, studio.recolor);
    if (list.length === 0) return null;
    return list.map((l) => t(`glossy_skin.recolor_target_${l.target}`)).join(' + ');
  }, [studio.recolor, studio.recolorLayers, t]);

  const skinSummary = useMemo(
    () => formatSkinSummary(studio.level, studio.skinTanAmount, t),
    [studio.level, studio.skinTanAmount, t],
  );

  const wetClothSummary =
    studio.wetFx.preset !== 'off'
      ? t(`glossy_skin.wet_${studio.wetFx.preset}`)
      : studio.outfitFinish !== 'off'
        ? t(`glossy_skin.outfit_${studio.outfitFinish}`)
        : studio.stockingSheer > 0
          ? t('glossy_skin.stocking_badge', { pct: studio.stockingSheer })
          : null;

  const withDiscreteUndo =
    <A extends unknown[]>(fn: (...args: A) => void) =>
    (...args: A) => {
      onPushUndo();
      onMarkDirty();
      fn(...args);
    };

  const withBurstUndo =
    <A extends unknown[]>(burstKey: string, fn: (...args: A) => void) =>
    (...args: A) => {
      onRecordBurst(burstKey);
      onMarkDirty();
      fn(...args);
    };

  const markDirtyOnly =
    <A extends unknown[]>(fn: (...args: A) => void) =>
    (...args: A) => {
      onMarkDirty();
      fn(...args);
    };

  const resetTabWithHistory = (tab: 'skin' | 'wet_cloth' | 'recolor') => () => {
    onPushUndo();
    onMarkDirty();
    studio.handleResetTab(tab);
  };

  const sections: AccordionSectionItem[] = [
    {
      id: 'looks',
      ...ACCORDION_META.looks,
      renderContent: () => (
        <LooksTab
          busy={studio.busy}
          recipes={studio.recipes}
          activeRecipeId={activeRecipeId}
          onApplyRecipe={onApplyRecipeWithBody}
          onSaveRecipe={onSaveRecipeWithBody}
          onDeleteRecipe={studio.handleDeleteRecipe}
          onExportRecipes={studio.handleExportRecipes}
          onImportRecipes={(file) => void studio.handleImportRecipes(file)}
        />
      ),
    },
    {
      id: 'skin',
      ...ACCORDION_META.skin,
      hasDot:
        studio.level !== 'none' ||
        studio.skinTanAmount !== 0 ||
        studio.skinContourAmount > 0 ||
        (studio.skinHighlightIntensity ?? 0) > 0,
      summary: skinSummary,
      renderContent: () => (
        <SkinTab
          plan={plan}
          busy={studio.busy}
          isRestoreNormal={studio.isRestoreNormal}
          level={studio.level}
          finish={studio.finish}
          sphereStrength={studio.sphereStrength}
          skinTanAmount={studio.skinTanAmount}
          skinContourAmount={studio.skinContourAmount}
          skinHighlightIntensity={studio.skinHighlightIntensity}
          skinHighlightTone={studio.skinHighlightTone}
          skinTanUndertone={studio.skinTanUndertone}
          autoSyncFace={studio.autoSyncFace}
          preserveBlush={studio.preserveBlush}
          subtleFaceGloss={studio.subtleFaceGloss}
          scope={studio.scope}
          blackEdgeSuppression={studio.blackEdgeSuppression}
          downloadingFace={studio.downloadingFace}
          importingFace={studio.importingFace}
          onSelectLevel={withDiscreteUndo(studio.handleSelectLevel)}
          onSetLevelOff={withDiscreteUndo(() => studio.setLevel('none'))}
          onSetFinish={withDiscreteUndo(studio.setFinish)}
          onSetSkinTanAmount={withBurstUndo('skinTanAmount', studio.setSkinTanAmount)}
          onSetSkinContourAmount={withBurstUndo('skinContourAmount', studio.setSkinContourAmount)}
          onSetSkinHighlightIntensity={withBurstUndo(
            'skinHighlightIntensity',
            studio.setSkinHighlightIntensity,
          )}
          onSetSkinHighlightTone={withDiscreteUndo(studio.setSkinHighlightTone)}
          onSetSkinTanUndertone={withDiscreteUndo(studio.setSkinTanUndertone)}
          onSetAutoSyncFace={markDirtyOnly(studio.setAutoSyncFace)}
          onSetPreserveBlush={markDirtyOnly(studio.setPreserveBlush)}
          onSetSubtleFaceGloss={markDirtyOnly(studio.setSubtleFaceGloss)}
          onSetScope={markDirtyOnly(studio.setScope)}
          onSetBlackEdgeSuppression={markDirtyOnly(studio.setBlackEdgeSuppression)}
          onDownloadFace={() => void studio.handleDownloadFace()}
          onImportFaceAuto={() => void studio.handleImportFace(null, folderName)}
          onImportFaceFolder={() => {
            void (async () => {
              try {
                const selected = await openDialog({ directory: true, multiple: false });
                if (typeof selected === 'string') {
                  await studio.handleImportFace(selected, folderName);
                }
              } catch {
                // User cancelled or dialog unavailable.
              }
            })();
          }}
          onResetTab={resetTabWithHistory('skin')}
        />
      ),
    },
    {
      id: 'wet_cloth',
      ...ACCORDION_META.wet_cloth,
      hasDot:
        studio.wetFx.preset !== 'off' || studio.outfitFinish !== 'off' || studio.stockingSheer > 0,
      summary: wetClothSummary,
      renderContent: () => (
        <WetClothTab
          busy={studio.busy}
          hasEntries={Boolean(plan?.entries.length)}
          hasUnmatchedNormalMap={Boolean(plan?.has_unmatched_normal_map)}
          wetFx={studio.wetFx}
          outfitFinish={studio.outfitFinish}
          stockingTintHex={studio.stockingTintHex}
          stockingSheer={studio.stockingSheer}
          stockingTarget={studio.stockingTarget}
          clusterK={studio.clusterK}
          clusterResult={studio.clusterResult}
          clusterBusy={studio.clusterBusy}
          selectedClusterIds={studio.selectedClusterIds}
          onChangeWetFx={withBurstUndo('wetFx', studio.setWetFx)}
          onChangeOutfitFinish={withDiscreteUndo(studio.setOutfitFinish)}
          onChangeStockingTintHex={withBurstUndo('stockingTintHex', studio.setStockingTintHex)}
          onChangeStockingSheer={withBurstUndo('stockingSheer', studio.setStockingSheer)}
          onChangeStockingTarget={withDiscreteUndo(studio.setStockingTarget)}
          onChangeClusterK={withDiscreteUndo(studio.handleChangeClusterK)}
          onDetectClusters={studio.handleDetectClusters}
          onToggleCluster={withDiscreteUndo(studio.handleToggleCluster)}
          onClearClusters={withDiscreteUndo(studio.handleClearClusters)}
          onResetTab={resetTabWithHistory('wet_cloth')}
        />
      ),
    },
    {
      id: 'recolor',
      ...ACCORDION_META.recolor,
      hasDot: Boolean(activeColorSummary),
      summary: activeColorSummary,
      renderContent: () => (
        <RecolorTab
          busy={studio.busy}
          recolor={studio.recolor}
          recolorLayers={studio.recolorLayers}
          uvTolerance={studio.uvTolerance}
          uvPickResult={studio.uvPickResult}
          hasPairedDiffuse={activeEntryHasPairedDiffuse}
          matchingHairImage={studio.extractingHairPalette}
          activeUvLayerIdx={studio.activeUvLayerIdx}
          onSelectUvLayerIdx={studio.setActiveUvLayerIdx}
          onChangeRecolorLayers={withBurstUndo('recolorLayers', studio.handleChangeRecolorLayers)}
          onChangeUvTolerance={(next) => {
            onMarkDirty();
            studio.setUvTolerance(next);
          }}
          onMatchHairFromImage={() => {
            void (async () => {
              try {
                const selected = await openDialog({
                  multiple: false,
                  filters: [
                    {
                      name: 'Images',
                      extensions: ['png', 'jpg', 'jpeg', 'webp', 'bmp', 'dds'],
                    },
                  ],
                });
                if (typeof selected === 'string') {
                  const ok = await studio.handleExtractHairPalette(selected, onPushUndo);
                  if (ok) onMarkDirty();
                }
              } catch {
                // User cancelled or dialog unavailable.
              }
            })();
          }}
          onResetTab={resetTabWithHistory('recolor')}
        />
      ),
    },
    {
      id: 'body_shape',
      ...ACCORDION_META.body_shape,
      hasDot: !bodyShape.isNeutral || Boolean(bodyShape.plan?.has_any_backup),
      summary: !bodyShape.isNeutral ? t('glossy_skin.active_custom') : null,
      renderContent: () => (
        <BodyShapeTab
          plan={bodyShape.plan}
          loading={bodyShape.loading}
          busy={bodyShape.busy}
          params={bodyShape.params}
          selectedPaths={bodyShape.selectedPaths}
          isNeutral={bodyShape.isNeutral}
          editingSavedVariant={Boolean(activeSavedVariant)}
          onChangeParams={onBodyParamsChange}
          onApplyPreset={onBodyPreset}
          onReset={onBodyReset}
          onTogglePath={(rel) => {
            onMarkDirty();
            bodyShape.togglePath(rel);
          }}
          onTestJiggle={() => viewportHandleRef.current?.triggerJiggleImpulse?.(0.85)}
          onApply={() => {
            void (async () => {
              const ok = await bodyShape.handleApply();
              if (ok && studio.isRestoreNormal) onMarkClean();
            })();
          }}
          onRevert={() => void bodyShape.handleRevert()}
        />
      ),
    },
    {
      id: 'parts_keys',
      ...ACCORDION_META.parts_keys,
      hasDot: partsKeys.dirtyCount > 0,
      summary: partsKeys.dirtyCount > 0 ? `${partsKeys.dirtyCount}` : null,
      renderContent: () => (
        <PartsKeysTab
          prefs={partsKeys.prefs}
          loading={partsKeys.loading}
          busy={partsKeys.busy}
          drafts={partsKeys.drafts}
          dirtyCount={partsKeys.dirtyCount}
          onRebindKey={(cycle, nextKey, field) => {
            void partsKeys.handleRebindKey(cycle, nextKey, field);
          }}
          onChangeDraft={partsKeys.setVarDraft}
          onSaveDefaults={() => void partsKeys.handleSaveDefaults()}
          onEnablePersist={() => void partsKeys.handleEnablePersist()}
          onRestoreOrig={() => void partsKeys.handleRestoreOrig()}
          onApplyKeybindGuard={(options) => void partsKeys.handleApplyKeybindGuard(options)}
        />
      ),
    },
    {
      id: 'fix_tools',
      ...ACCORDION_META.fix_tools,
      renderContent: () => (
        <FixToolsTab
          gameId={gameId}
          folderPath={folderPath}
          plan={plan}
          bodyPlan={bodyShape.plan}
          prefs={partsKeys.prefs}
          texPlan={modDoctor.texPlan}
          texBackup={modDoctor.texBackup}
          modProfile={modDoctor.modProfile}
          loading={modDoctor.loading}
          busy={studio.busy || bodyShape.busy || partsKeys.busy || modDoctor.busy}
          downloadingFace={studio.downloadingFace}
          onRescan={() => {
            void modDoctor.scan();
            void studio.reloadPreview();
            void bodyShape.reloadPlan();
            void partsKeys.reloadPrefs();
          }}
          onDownloadFace={() => void studio.handleDownloadFace()}
          onEnablePersist={() => void partsKeys.handleEnablePersist()}
          onOptimize2k={() => void modDoctor.handleOptimize2k()}
          onRestoreTextures={() => void modDoctor.handleRestoreTextures()}
          onRestoreAll={onRestoreAll}
          onAutoVariantMutated={onAutoVariantMutated}
          onOpenMerger={onOpenMerger}
        />
      ),
    },
  ];

  return (
    <StudioAccordion
      activeTab={studio.activeTab}
      hasZzmiSlotfix={Boolean(plan?.has_zzmi_slotfix)}
      sections={sections}
      onSelectTab={onSelectTab}
    />
  );
}
