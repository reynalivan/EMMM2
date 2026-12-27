import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import {
  Download,
  FolderInput,
  Loader2,
  PanelRightClose,
  PanelRightOpen,
  RotateCcw,
  Sun,
  X,
} from 'lucide-react';
import { open as openDialog } from '@tauri-apps/plugin-dialog';
import { useTranslation } from 'react-i18next';
import { commands } from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { toast } from '@/shared/ui/toast';
import {
  DEFAULT_LIGHTING_CONFIG,
  savePersistedLightingConfig,
  type Mod3dLightingConfig,
  type WireframeMode,
} from '../model/lightingConfig';
import { resolveShaderProfile } from '../model/shaderProfiles';
import { buildDefaultToggleVars, computeHiddenDrawIdsByCondition } from '../engine/conditionEval';
import type { Mod3dScenePayload, WebGpuViewportHandle } from '../engine/webGpuEngine';
import { LiveMod3dViewport } from './LiveMod3dViewport';
import { LightingTabPanel } from './studio/LightingTabPanel';
import { MaterialTabPanel } from './studio/MaterialTabPanel';
import { PartsTabPanel, TogglesTabPanel } from './studio/TogglesAndPartsPanels';

interface LightingStudioModalProps {
  open: boolean;
  gameId?: string | null;
  folderPath?: string | null;
  payload: Mod3dScenePayload;
  initialConfig: Mod3dLightingConfig;
  isLoading?: boolean;
  warnings?: string[];
  onConfigChange: (next: Mod3dLightingConfig) => void;
  onToggleVarsChange?: (next: Record<string, number>) => void;
  onClose: () => void;
  onFaceImported?: () => void;
}

export function LightingStudioModal({
  open,
  gameId,
  folderPath,
  payload,
  initialConfig,
  isLoading = false,
  warnings = [],
  onConfigChange,
  onToggleVarsChange,
  onClose,
  onFaceImported,
}: LightingStudioModalProps) {
  const { t } = useTranslation(['preview', 'common']);
  const [importingFace, setImportingFace] = useState(false);
  const [downloadingFace, setDownloadingFace] = useState(false);
  const [importGuideOpen, setImportGuideOpen] = useState(false);
  const canImportFace =
    Boolean(gameId) &&
    (payload.profileId === 'gimi_toon' ||
      payload.profileId === 'zzmi_packed' ||
      payload.profileId === 'generic_unlit') &&
    !payload.meshes.some((m) => /face/i.test(m.label ?? ''));

  const getCharNameHint = useCallback(() => {
    const labelHint = payload.meshes.find((m) => (m.label ?? '').trim().length > 0)?.label;
    const rawName = (labelHint ?? payload.title).replace(/^(DISABLED\s+|disabled\s+)/, '');
    return rawName.replace(/[^a-zA-Z0-9_-]/g, '') || 'Character';
  }, [payload.meshes, payload.title]);

  const runFaceImport = useCallback(
    async (dumpDir: string | null) => {
      if (!gameId || importingFace) return;
      setImportingFace(true);
      const charName = getCharNameHint();
      try {
        const res = await commands.importMod3dFaceFromFrameDumpCmd(
          gameId,
          charName,
          dumpDir,
          folderPath ?? null,
        );
        toast.success(
          t('preview:studio3d.import_face_success', {
            count: res.imported_files,
            character: res.character_name,
          }),
        );
        setImportGuideOpen(false);
        onFaceImported?.();
      } catch (err) {
        toast.error(t('preview:studio3d.import_face_failed', { error: formatAppError(err) }));
      } finally {
        setImportingFace(false);
      }
    },
    [folderPath, gameId, getCharNameHint, importingFace, onFaceImported, t],
  );

  const handleDownloadFace = useCallback(async () => {
    if (!gameId || !folderPath || downloadingFace) return false;
    setDownloadingFace(true);
    try {
      const downloaded = await commands.downloadMod3dFaceAssetsCmd(gameId, folderPath);
      if (downloaded) {
        toast.success(t('preview:studio3d.download_face_success'));
        onFaceImported?.();
      } else {
        toast.info(t('preview:studio3d.download_face_not_found'));
      }
      return downloaded;
    } catch (err) {
      toast.error(t('preview:studio3d.download_face_failed', { error: formatAppError(err) }));
      return false;
    } finally {
      setDownloadingFace(false);
    }
  }, [downloadingFace, folderPath, gameId, onFaceImported, t]);

  const handlePickImportFolder = useCallback(async () => {
    try {
      const selected = await openDialog({ directory: true, multiple: false });
      if (typeof selected === 'string') {
        await runFaceImport(selected);
      }
    } catch (err) {
      toast.error(t('preview:studio3d.import_face_failed', { error: formatAppError(err) }));
    }
  }, [runFaceImport, t]);
  const [config, setConfig] = useState<Mod3dLightingConfig>(initialConfig);
  const [hiddenDrawIds, setHiddenDrawIds] = useState<ReadonlySet<string>>(() => new Set());
  const [toggleVars, setToggleVars] = useState<Record<string, number>>(() =>
    buildDefaultToggleVars(payload.toggles),
  );
  const [activeTab, setActiveTab] = useState<'toggles' | 'parts' | 'look' | null>(null);
  const [sidebarOpen, setSidebarOpen] = useState(true);
  const viewportHandleRef = useRef<WebGpuViewportHandle | null>(null);
  const profile = resolveShaderProfile(payload.profileId);
  const toggles = useMemo(() => payload.toggles ?? [], [payload.toggles]);
  const hasToggles = toggles.length > 0;
  const hasParts = payload.meshes.length > 0;
  const defaultTab = hasToggles ? 'toggles' : 'look';
  const effectiveTab =
    activeTab === null ||
    (activeTab === 'parts' && !hasParts) ||
    (activeTab === 'toggles' && !hasToggles)
      ? defaultTab
      : activeTab;
  const effectiveHiddenDrawIds = useMemo(() => {
    const condHidden = computeHiddenDrawIdsByCondition(payload.meshes, toggleVars);
    if (hiddenDrawIds.size === 0) return condHidden;
    const merged = new Set(condHidden);
    for (const id of hiddenDrawIds) merged.add(id);
    return merged;
  }, [hiddenDrawIds, payload.meshes, toggleVars]);

  const update = useCallback(
    (next: Mod3dLightingConfig) => {
      setConfig(next);
      savePersistedLightingConfig(next, gameId);
      onConfigChange(next);
    },
    [gameId, onConfigChange],
  );

  useEffect(() => {
    setConfig(initialConfig);
  }, [initialConfig, open]);

  const applyToggleVars = useCallback(
    (next: Record<string, number>) => {
      setToggleVars(next);
      onToggleVarsChange?.(next);
    },
    [onToggleVarsChange],
  );

  const modIdentity = folderPath ?? payload.title;
  const toggleVarSchemaKey = useMemo(
    () => toggles.map((item) => item.var_name).join('\0'),
    [toggles],
  );
  const resetKey = `${open ? '1' : '0'}\0${modIdentity}\0${toggleVarSchemaKey}`;
  const lastResetKeyRef = useRef<string>(resetKey);

  useEffect(() => {
    if (lastResetKeyRef.current === resetKey) return;
    lastResetKeyRef.current = resetKey;
    setHiddenDrawIds(new Set());
    setToggleVars(buildDefaultToggleVars(toggles));
  }, [resetKey, toggles]);

  useEffect(() => {
    if (!open) return;
    const handleKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault();
        onClose();
        return;
      }
      const target = event.target as HTMLElement | null;
      if (
        target &&
        (target.tagName === 'INPUT' || target.tagName === 'SELECT' || target.tagName === 'TEXTAREA')
      ) {
        return;
      }
      if (event.metaKey || event.ctrlKey || event.altKey) return;
      const key = event.key.toLowerCase();
      if (key === 'w') {
        event.preventDefault();
        const order: WireframeMode[] = ['fill', 'wireframe', 'overlay'];
        const nextMode = order[(order.indexOf(config.wireframeMode) + 1) % order.length];
        update({ ...config, wireframeMode: nextMode, wireframe: nextMode === 'wireframe' });
      } else if (key === 'n') {
        event.preventDefault();
        update({ ...config, recomputeNormals: !config.recomputeNormals });
      } else if (key === 'r') {
        event.preventDefault();
        viewportHandleRef.current?.resetView();
      }
    };
    window.addEventListener('keydown', handleKey);
    return () => window.removeEventListener('keydown', handleKey);
  }, [open, onClose, config, update]);

  if (!open) return null;

  const patch = <K extends keyof Mod3dLightingConfig>(key: K, value: Mod3dLightingConfig[K]) => {
    update({ ...config, [key]: value });
  };

  const toggleDrawHidden = (id: string) => {
    setHiddenDrawIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  return createPortal(
    <dialog
      open
      className="modal modal-open p-4"
      aria-label={t('preview:studio3d.title')}
      onCancel={(event) => {
        event.preventDefault();
        onClose();
      }}
    >
      <div className="modal-box flex h-[min(86vh,760px)] w-full max-w-5xl flex-col gap-0 overflow-hidden border border-base-content/10 bg-base-100 p-0">
        <header className="flex items-center justify-between border-b border-base-content/10 px-4 py-3">
          <div className="flex min-w-0 items-center gap-2">
            <Sun size={16} className="shrink-0 text-primary" aria-hidden="true" />
            <h2 className="truncate text-sm font-semibold text-base-content">
              {t('preview:studio3d.title')} — {payload.title}
            </h2>
            <span className="badge badge-outline badge-xs shrink-0">{profile.label}</span>
            {warnings.length > 0 && (
              <span className="badge badge-warning badge-xs shrink-0" title={warnings.join('\n')}>
                {t('preview:studio3d.warnings_count', { count: warnings.length })}
              </span>
            )}
          </div>
          <div className="flex items-center gap-1.5">
            <button
              type="button"
              className="btn btn-circle btn-ghost btn-sm"
              aria-label={t('preview:studio3d.toggle_panel')}
              aria-pressed={sidebarOpen}
              title={t('preview:studio3d.toggle_panel')}
              onClick={() => setSidebarOpen((prev) => !prev)}
            >
              {sidebarOpen ? (
                <PanelRightClose size={16} aria-hidden="true" />
              ) : (
                <PanelRightOpen size={16} aria-hidden="true" />
              )}
            </button>
            <button
              type="button"
              className="btn btn-circle btn-ghost btn-sm"
              aria-label={t('preview:studio3d.close')}
              onClick={onClose}
            >
              <X size={16} aria-hidden="true" />
            </button>
          </div>
        </header>

        <div
          className={`grid min-h-0 flex-1 grid-cols-1 ${
            sidebarOpen ? 'md:grid-cols-[1fr_290px]' : 'md:grid-cols-1'
          }`}
        >
          <div className="relative min-h-[260px] bg-base-300">
            <LiveMod3dViewport
              gameId={gameId ?? null}
              folderPath={folderPath ?? ''}
              title={payload.title}
              thumbnailPath={null}
              profileId={payload.profileId}
              config={config}
              qualityTier="studio"
              payloadOverride={payload}
              isLoadingOverride={isLoading}
              hiddenDrawIdsOverride={effectiveHiddenDrawIds}
              showControls
              onDownloadFace={gameId && folderPath ? handleDownloadFace : undefined}
              downloadingFace={downloadingFace}
              onViewportHandle={(handle) => {
                viewportHandleRef.current = handle;
              }}
              className="h-full w-full"
            />
          </div>

          {sidebarOpen && (
            <aside className="flex min-h-0 flex-col border-t border-base-content/10 bg-base-200/40 text-xs md:border-l md:border-t-0">
              <div className="shrink-0 border-b border-base-content/10 px-3 py-2">
                <div
                  role="tablist"
                  aria-label={t('preview:studio3d.title')}
                  className={`grid gap-1 rounded-lg bg-base-300/60 p-0.5 ${
                    hasToggles && hasParts
                      ? 'grid-cols-3'
                      : hasToggles || hasParts
                        ? 'grid-cols-2'
                        : 'grid-cols-1'
                  }`}
                >
                  {hasToggles && (
                    <button
                      type="button"
                      role="tab"
                      aria-selected={effectiveTab === 'toggles'}
                      className={`btn btn-ghost btn-xs h-7 min-h-7 gap-1 px-2 ${
                        effectiveTab === 'toggles'
                          ? 'bg-base-100 font-semibold text-primary shadow-sm'
                          : 'text-base-content/65 hover:text-base-content'
                      }`}
                      onClick={() => setActiveTab('toggles')}
                    >
                      <span>{t('preview:studio3d.tab_toggles')}</span>
                      <span className="tabular-nums opacity-65">{toggles.length}</span>
                    </button>
                  )}
                  {hasParts && (
                    <button
                      type="button"
                      role="tab"
                      aria-selected={effectiveTab === 'parts'}
                      className={`btn btn-ghost btn-xs h-7 min-h-7 gap-1 px-2 ${
                        effectiveTab === 'parts'
                          ? 'bg-base-100 font-semibold text-primary shadow-sm'
                          : 'text-base-content/65 hover:text-base-content'
                      }`}
                      onClick={() => setActiveTab('parts')}
                    >
                      <span>{t('preview:studio3d.tab_parts')}</span>
                      <span className="tabular-nums opacity-65">{payload.meshes.length}</span>
                    </button>
                  )}
                  <button
                    type="button"
                    role="tab"
                    aria-selected={effectiveTab === 'look'}
                    className={`btn btn-ghost btn-xs h-7 min-h-7 px-2 ${
                      effectiveTab === 'look'
                        ? 'bg-base-100 font-semibold text-primary shadow-sm'
                        : 'text-base-content/65 hover:text-base-content'
                    }`}
                    onClick={() => setActiveTab('look')}
                  >
                    {t('preview:studio3d.tab_look')}
                  </button>
                </div>
              </div>

              <div className="flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto p-4">
                {effectiveTab === 'toggles' && hasToggles && (
                  <TogglesTabPanel
                    toggles={toggles}
                    toggleVars={toggleVars}
                    onApplyToggleVars={applyToggleVars}
                  />
                )}

                {effectiveTab === 'parts' && hasParts && (
                  <PartsTabPanel
                    meshes={payload.meshes}
                    hiddenCount={hiddenDrawIds.size}
                    effectiveHiddenDrawIds={effectiveHiddenDrawIds}
                    onResetHidden={() => setHiddenDrawIds(new Set())}
                    onToggleHidden={toggleDrawHidden}
                  />
                )}

                {effectiveTab === 'look' && (
                  <>
                    <LightingTabPanel config={config} onUpdate={update} onPatch={patch} />
                    <div className="divider my-0" />
                    <MaterialTabPanel
                      config={config}
                      hasEmissionMap={payload.hasEmissionMap}
                      onUpdate={update}
                      onPatch={patch}
                    />
                  </>
                )}
              </div>

              {(effectiveTab === 'look' || canImportFace) && (
                <div className="shrink-0 space-y-2 border-t border-base-content/10 px-4 py-3">
                  {canImportFace && (
                    <div className="flex flex-wrap gap-1.5">
                      {Boolean(folderPath) && (
                        <button
                          type="button"
                          className="btn btn-primary btn-xs flex-1 gap-1"
                          disabled={downloadingFace || importingFace}
                          onClick={() => void handleDownloadFace()}
                        >
                          {downloadingFace ? (
                            <Loader2 size={12} className="animate-spin" aria-hidden="true" />
                          ) : (
                            <Download size={12} aria-hidden="true" />
                          )}
                          {downloadingFace
                            ? t('preview:studio3d.downloading_face')
                            : t('preview:studio3d.download_face')}
                        </button>
                      )}
                      <button
                        type="button"
                        className="btn btn-outline btn-xs flex-1 gap-1"
                        disabled={importingFace || downloadingFace}
                        onClick={() => setImportGuideOpen(true)}
                      >
                        <FolderInput size={12} aria-hidden="true" />
                        {t('preview:studio3d.import_face')}
                      </button>
                    </div>
                  )}
                  {effectiveTab === 'look' && (
                    <button
                      type="button"
                      className="btn btn-outline btn-xs w-full gap-1"
                      onClick={() => update(DEFAULT_LIGHTING_CONFIG)}
                    >
                      <RotateCcw size={12} aria-hidden="true" />
                      {t('preview:studio3d.reset')}
                    </button>
                  )}
                </div>
              )}
            </aside>
          )}
        </div>
      </div>
      <form method="dialog" className="modal-backdrop">
        <button type="button" onClick={onClose}>
          {t('preview:studio3d.close')}
        </button>
      </form>
      {importGuideOpen && (
        <div className="fixed inset-0 z-[60] flex items-center justify-center bg-black/50 p-4">
          <section
            role="dialog"
            aria-modal="true"
            aria-label={t('preview:studio3d.import_face_dialog.title')}
            className="w-full max-w-md rounded-xl border border-base-content/15 bg-base-100 p-4 shadow-xl"
          >
            <div className="flex items-start justify-between gap-2">
              <h3 className="text-sm font-semibold text-base-content">
                {t('preview:studio3d.import_face_dialog.title')}
              </h3>
              <button
                type="button"
                className="btn btn-circle btn-ghost btn-xs"
                aria-label={t('preview:studio3d.close')}
                onClick={() => setImportGuideOpen(false)}
              >
                <X size={14} aria-hidden="true" />
              </button>
            </div>
            <p className="mt-2 text-xs leading-5 text-base-content/70">
              {t('preview:studio3d.import_face_dialog.body')}
            </p>
            <div className="mt-3 space-y-2 text-xs">
              <div className="rounded-lg border border-base-300 p-2.5">
                <p className="font-medium text-base-content">
                  {t('preview:studio3d.import_face_dialog.opt_auto_title')}
                </p>
                <p className="mt-0.5 text-base-content/60">
                  {t('preview:studio3d.import_face_dialog.opt_auto_desc')}
                </p>
                <button
                  type="button"
                  className="btn btn-primary btn-xs mt-2"
                  disabled={importingFace}
                  onClick={() => void runFaceImport(null)}
                >
                  {t('preview:studio3d.import_face_dialog.opt_auto_btn')}
                </button>
              </div>
              <div className="rounded-lg border border-base-300 p-2.5">
                <p className="font-medium text-base-content">
                  {t('preview:studio3d.import_face_dialog.opt_manual_title')}
                </p>
                <p className="mt-0.5 text-base-content/60">
                  {t('preview:studio3d.import_face_dialog.opt_manual_desc')}
                </p>
                <button
                  type="button"
                  className="btn btn-outline btn-xs mt-2"
                  disabled={importingFace}
                  onClick={() => void handlePickImportFolder()}
                >
                  {t('preview:studio3d.import_face_dialog.opt_manual_btn')}
                </button>
              </div>
            </div>
          </section>
        </div>
      )}
    </dialog>,
    document.body,
  );
}
