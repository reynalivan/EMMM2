import {
  AlertTriangle,
  CheckCircle2,
  Download,
  Gauge,
  Info,
  Layers,
  Loader2,
  RefreshCw,
  RotateCcw,
  ShieldCheck,
} from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type {
  BodyShapePreviewPlan,
  GlossyPreviewPlan,
  ModPreferencesDto,
  ModProfile,
  TextureBackupSummary,
  TextureBatchPlan,
} from '@/shared/api/tauri/bindings.gen';
import { AutoVariantSection } from './AutoVariantSection';

interface FixToolsTabProps {
  gameId?: string;
  folderPath?: string;
  plan: GlossyPreviewPlan | null;
  bodyPlan: BodyShapePreviewPlan | null;
  prefs: ModPreferencesDto | null;
  texPlan: TextureBatchPlan | null;
  texBackup: TextureBackupSummary | null;
  modProfile?: ModProfile | null;
  loading: boolean;
  busy: boolean;
  downloadingFace: boolean;
  onRescan: () => void;
  onDownloadFace: () => void;
  onEnablePersist: () => void;
  onOptimize2k: () => void;
  onRestoreTextures: () => void;
  onRestoreAll: () => void;
  onAutoVariantMutated?: () => void;
  onOpenMerger?: () => void;
}

function formatMb(bytes: number | undefined): string {
  if (!bytes || bytes <= 0) return '0';
  return (bytes / (1024 * 1024)).toFixed(1);
}

export function FixToolsTab({
  gameId,
  folderPath,
  plan,
  bodyPlan,
  prefs,
  texPlan,
  texBackup,
  modProfile = null,
  loading,
  busy,
  downloadingFace,
  onRescan,
  onDownloadFace,
  onEnablePersist,
  onOptimize2k,
  onRestoreTextures,
  onRestoreAll,
  onAutoVariantMutated,
  onOpenMerger,
}: FixToolsTabProps) {
  const { t } = useTranslation('common');

  const hasDdsBackup = Boolean(plan?.has_any_backup);
  const hasBodyBackup = Boolean(bodyPlan?.has_any_backup);
  const hasIniBackup = Boolean(prefs?.has_orig_backup);
  const hasTexBackup = (texBackup?.file_count ?? 0) > 0;
  const hasAnyRestore = hasDdsBackup || hasBodyBackup || hasIniBackup || hasTexBackup;

  const missingFace = Boolean(plan && !plan.has_own_face_diffuse && !plan.auto_face_available);
  const faceConflicts = plan?.face_hash_conflicts ?? [];
  const unpersistedCount = prefs?.unpersisted_count ?? 0;
  const actionableTex = texPlan?.actionable_count ?? 0;
  const savedVramMb = formatMb(texPlan?.est_saved_vram_bytes);

  return (
    <div className="flex flex-col gap-4">
      <div className="flex flex-col gap-3 rounded-2xl border border-base-content/10 bg-base-200/35 p-4">
        <div className="flex items-center justify-between gap-2">
          <span className="text-[13px] font-semibold">{t('glossy_skin.doctor_title')}</span>
          <button
            type="button"
            className="btn btn-ghost btn-sm gap-1.5"
            disabled={loading || busy}
            onClick={onRescan}
          >
            {loading ? (
              <Loader2 size={13} className="animate-spin" aria-hidden="true" />
            ) : (
              <RefreshCw size={13} aria-hidden="true" />
            )}
            {t('glossy_skin.doctor_rescan')}
          </button>
        </div>

        <div className="flex flex-col gap-2 text-xs">
          {/* Backup status */}
          <div className="flex items-center justify-between gap-2 rounded-xl border border-base-content/10 bg-base-100/50 px-3.5 py-2.5">
            <span className="inline-flex items-center gap-2">
              <CheckCircle2
                size={14}
                className={hasAnyRestore ? 'text-success' : 'opacity-45'}
                aria-hidden="true"
              />
              <span>
                {hasAnyRestore
                  ? t('glossy_skin.doctor_backup_active')
                  : t('glossy_skin.doctor_backup_clean')}
              </span>
            </span>
            {hasAnyRestore && (
              <span className="badge badge-success badge-outline badge-xs">
                {[
                  hasDdsBackup ? 'DDS' : null,
                  hasBodyBackup ? 'Mesh' : null,
                  hasIniBackup ? 'INI' : null,
                  hasTexBackup ? '2K' : null,
                ]
                  .filter(Boolean)
                  .join(' · ')}
              </span>
            )}
          </div>

          {/* Missing Face */}
          {missingFace && (
            <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-warning/30 bg-warning/10 px-3 py-2">
              <span className="inline-flex items-center gap-2">
                <AlertTriangle size={14} className="text-warning" aria-hidden="true" />
                <span>{t('glossy_skin.auto_sync_face_missing')}</span>
              </span>
              <button
                type="button"
                className="btn btn-accent btn-xs gap-1"
                disabled={downloadingFace || busy}
                onClick={onDownloadFace}
              >
                {downloadingFace ? (
                  <Loader2 size={11} className="animate-spin" aria-hidden="true" />
                ) : (
                  <Download size={11} aria-hidden="true" />
                )}
                {t('glossy_skin.download_face')}
              </button>
            </div>
          )}

          {/* Face Hash Conflicts */}
          {faceConflicts.length > 0 && (
            <div className="flex items-start gap-2 rounded-lg border border-warning/30 bg-warning/10 px-3 py-2">
              <AlertTriangle
                size={14}
                className="mt-0.5 shrink-0 text-warning"
                aria-hidden="true"
              />
              <div className="min-w-0">
                <div>
                  {t('glossy_skin.face_conflict_guarded', {
                    count: faceConflicts.length,
                    first: faceConflicts[0],
                  })}
                </div>
                <div className="truncate text-[10px] opacity-65">{faceConflicts.join(', ')}</div>
              </div>
            </div>
          )}

          {/* Unpersisted toggles */}
          {unpersistedCount > 0 && (
            <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-warning/30 bg-warning/10 px-3 py-2">
              <span className="inline-flex items-center gap-2">
                <AlertTriangle size={14} className="text-warning" aria-hidden="true" />
                <span>{t('glossy_skin.parts_persist_hint', { count: unpersistedCount })}</span>
              </span>
              <button
                type="button"
                className="btn btn-warning btn-xs gap-1"
                disabled={busy}
                onClick={onEnablePersist}
              >
                <ShieldCheck size={12} aria-hidden="true" />
                {t('glossy_skin.parts_enable_persist')}
              </button>
            </div>
          )}

          {/* ModProfile Diagnostics */}
          {modProfile && modProfile.diagnostic_badges.length > 0 && (
            <div className="flex flex-col gap-1.5 rounded-lg border border-base-content/10 bg-base-100/50 px-3 py-2">
              <div className="flex flex-wrap items-center gap-1.5">
                {modProfile.diagnostic_badges.map((badge) => (
                  <span
                    key={badge}
                    className="badge badge-ghost badge-xs border border-base-content/15"
                  >
                    {badge}
                  </span>
                ))}
                <span className="ml-auto font-mono text-[10px] opacity-60">
                  {`${modProfile.textures.length} · ${modProfile.up_axis}`}
                </span>
              </div>
              {modProfile.textures.some((tex) => tex.has_srgb_mismatch_warning) && (
                <div className="flex items-center gap-1.5 text-[11px] text-warning">
                  <AlertTriangle size={12} className="shrink-0" aria-hidden="true" />
                  <span>{t('glossy_skin.profile_srgb_hint')}</span>
                </div>
              )}
              {(() => {
                const ambCount = modProfile.textures.filter(
                  (tex) => tex.confidence === 'ambiguous',
                ).length;
                return ambCount > 0 ? (
                  <div className="flex items-center gap-1.5 text-[11px] text-warning">
                    <AlertTriangle size={12} className="shrink-0" aria-hidden="true" />
                    <span>{t('glossy_skin.profile_ambiguous_hint', { count: ambCount })}</span>
                  </div>
                ) : null;
              })()}
              {modProfile.textures.length > 0 && (
                <details className="mt-0.5 text-[11px]">
                  <summary className="cursor-pointer select-none opacity-70 hover:opacity-100">
                    {t('glossy_skin.profile_evidence_toggle', {
                      count: modProfile.textures.length,
                    })}
                  </summary>
                  <div className="mt-1.5 flex max-h-40 flex-col gap-1 overflow-y-auto pr-1">
                    {modProfile.textures.slice(0, 24).map((tex) => {
                      const baseName = tex.rel_path.split('/').pop() ?? tex.rel_path;
                      const confBadge =
                        tex.confidence === 'ambiguous'
                          ? 'badge-warning badge-outline'
                          : tex.confidence === 'inferred_filename'
                            ? 'badge-ghost'
                            : 'badge-success badge-outline';
                      return (
                        <div
                          key={tex.rel_path}
                          className="flex flex-wrap items-center justify-between gap-1 rounded border border-base-content/10 bg-base-200/35 px-2 py-1"
                        >
                          <span className="max-w-[155px] truncate font-mono text-[10px]">
                            {baseName}
                          </span>
                          <div className="flex flex-wrap items-center gap-1">
                            <span className={`badge badge-xs ${confBadge}`}>{tex.role}</span>
                            {(tex.evidence_reasons ?? []).slice(0, 2).map((reason) => (
                              <span key={reason} className="font-mono text-[9px] opacity-60">
                                {reason}
                              </span>
                            ))}
                          </div>
                        </div>
                      );
                    })}
                  </div>
                </details>
              )}
            </div>
          )}

          {/* ZZMI SlotFix / Unmatched NormalMap notices */}
          {plan?.has_zzmi_slotfix && (
            <div className="flex items-center gap-2 rounded-lg border border-info/25 bg-info/10 px-3 py-2">
              <Info size={14} className="shrink-0 text-info" aria-hidden="true" />
              <span>{t('glossy_skin.zzmi_slotfix_notice')}</span>
            </div>
          )}
          {plan?.has_unmatched_normal_map && (
            <div className="flex items-center gap-2 rounded-lg border border-info/25 bg-info/10 px-3 py-2">
              <Info size={14} className="shrink-0 text-info" aria-hidden="true" />
              <span>{t('glossy_skin.unmatched_normal_hint')}</span>
            </div>
          )}

          {/* Heavy 4K+ Textures */}
          <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-base-content/10 bg-base-100/50 px-3 py-2">
            <span className="inline-flex items-center gap-2">
              {actionableTex > 0 ? (
                <Gauge size={14} className="text-info" aria-hidden="true" />
              ) : (
                <CheckCircle2 size={14} className="text-success" aria-hidden="true" />
              )}
              <span>
                {loading && !texPlan
                  ? t('glossy_skin.scanning')
                  : actionableTex > 0
                    ? t('glossy_skin.doctor_heavy_textures', {
                        count: actionableTex,
                        mb: savedVramMb,
                      })
                    : t('glossy_skin.doctor_textures_ok')}
              </span>
            </span>
            <div className="flex items-center gap-1.5">
              {hasTexBackup && (
                <button
                  type="button"
                  className="btn btn-ghost btn-xs gap-1"
                  disabled={busy}
                  onClick={onRestoreTextures}
                >
                  <RotateCcw size={11} aria-hidden="true" />
                  {t('glossy_skin.doctor_restore_2k')}
                </button>
              )}
              {actionableTex > 0 && (
                <button
                  type="button"
                  className="btn btn-info btn-xs gap-1"
                  disabled={busy}
                  onClick={onOptimize2k}
                >
                  {busy && <Loader2 size={11} className="animate-spin" aria-hidden="true" />}
                  {t('glossy_skin.doctor_optimize_2k')}
                </button>
              )}
            </div>
          </div>
        </div>
      </div>

      {gameId && folderPath && (
        <AutoVariantSection
          gameId={gameId}
          folderPath={folderPath}
          disabled={busy}
          onMutated={onAutoVariantMutated}
        />
      )}

      {onOpenMerger && (
        <div className="flex flex-wrap items-center justify-between gap-2.5 rounded-2xl border border-base-content/10 bg-base-200/35 px-4 py-3 text-xs">
          <div className="min-w-0 flex-1">
            <div className="flex items-center gap-1.5 font-semibold text-base-content/90">
              <Layers size={14} className="shrink-0 text-primary" aria-hidden="true" />
              <span>{t('settings:maintenance.mod_merger.title')}</span>
            </div>
            <p className="text-[11px] opacity-70">{t('settings:maintenance.mod_merger.desc')}</p>
          </div>
          <button
            type="button"
            className="btn btn-outline btn-sm shrink-0 gap-1.5"
            disabled={busy}
            onClick={onOpenMerger}
          >
            <Layers size={12} aria-hidden="true" />
            {t('settings:maintenance.mod_merger.open')}
          </button>
        </div>
      )}

      {/* Restore All Original */}
      {hasAnyRestore && (
        <div className="flex flex-wrap items-center justify-between gap-2.5 rounded-2xl border border-error/25 bg-error/5 px-4 py-3 text-xs">
          <span className="opacity-85">{t('glossy_skin.doctor_restore_all_hint')}</span>
          <button
            type="button"
            className="btn btn-error btn-outline btn-sm gap-1.5"
            disabled={busy}
            onClick={onRestoreAll}
          >
            <RotateCcw size={13} aria-hidden="true" />
            {t('glossy_skin.doctor_restore_all')}
          </button>
        </div>
      )}
    </div>
  );
}
