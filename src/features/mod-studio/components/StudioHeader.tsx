import { useCallback, useRef, useState } from 'react';
import {
  ArrowLeft,
  Box,
  ChevronDown,
  Columns2,
  Download,
  Eye,
  Loader2,
  Redo2,
  Sparkles,
  Undo2,
} from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { GlossyPreviewPlan } from '@/shared/api/tauri/bindings.gen';
import { useDismissOnOutside } from '@/shared/hooks/useDismissOnOutside';
import { WindowControls } from '@/shared/ui/window/WindowControls';
import { formatActiveStudioParts } from '../lib/studioDomain';

interface StudioHeaderProps {
  folderName: string;
  plan: GlossyPreviewPlan | null;
  hasActiveShapeStatus: boolean;
  busy: boolean;
  canUndo: boolean;
  canRedo: boolean;
  snapshotASummary: string | null;
  snapshotBSummary: string | null;
  activeSlot: 'A' | 'B' | null;
  compareOriginal: boolean;
  show3dPreview: boolean;
  downloadingFace?: boolean;
  onDownloadFace?: () => void;
  onUndo: () => void;
  onRedo: () => void;
  onLoadSlot: (slot: 'A' | 'B') => void;
  onSaveSlot: (slot: 'A' | 'B') => void;
  onToggleCompareOriginal: () => void;
  onToggle3dPreview: () => void;
  onClose: () => void;
}

export function StudioHeader({
  folderName,
  plan,
  hasActiveShapeStatus,
  busy,
  canUndo,
  canRedo,
  snapshotASummary,
  snapshotBSummary,
  activeSlot,
  compareOriginal,
  show3dPreview,
  downloadingFace = false,
  onDownloadFace,
  onUndo,
  onRedo,
  onLoadSlot,
  onSaveSlot,
  onToggleCompareOriginal,
  onToggle3dPreview,
  onClose,
}: StudioHeaderProps) {
  const { t } = useTranslation('common');
  const [compareOpen, setCompareOpen] = useState(false);
  const compareRef = useRef<HTMLDivElement | null>(null);
  const closeCompare = useCallback(() => setCompareOpen(false), []);
  useDismissOnOutside(compareOpen, compareRef, closeCompare);

  const renderActiveBadge = () => {
    if (!plan) return null;
    if (!plan.has_any_backup && !hasActiveShapeStatus) {
      return <span className="badge badge-ghost badge-xs">{t('glossy_skin.active_normal')}</span>;
    }
    if (!plan.active_state && !hasActiveShapeStatus) {
      return (
        <span className="badge badge-info badge-outline badge-xs">
          {t('glossy_skin.backup_active')}
        </span>
      );
    }
    const parts = formatActiveStudioParts(
      plan.active_state,
      hasActiveShapeStatus,
      t,
      t('glossy_skin.active_custom'),
    );
    if (parts.length === 0) {
      return <span className="badge badge-ghost badge-xs">{t('glossy_skin.active_normal')}</span>;
    }
    return <span className="badge badge-primary badge-outline badge-xs">{parts.join(' · ')}</span>;
  };

  const renderProfileBadge = () => {
    const profile = plan?.mod_profile;
    if (!profile || profile.diagnostic_badges.length === 0) return null;
    const primary = profile.diagnostic_badges[0];
    const ambiguousCount = profile.ambiguous_texture_count ?? 0;
    const hasWarn = profile.has_srgb_lightmap_mismatch || ambiguousCount > 0;
    const tooltipParts = [
      profile.diagnostic_badges.join(' · '),
      `${profile.entity_kind} · ${profile.packaging} · ${profile.body_archetype}`,
    ];
    if (profile.has_srgb_lightmap_mismatch) {
      tooltipParts.push(t('glossy_skin.profile_srgb_hint'));
    }
    if (ambiguousCount > 0) {
      tooltipParts.push(t('glossy_skin.profile_ambiguous_hint', { count: ambiguousCount }));
    }
    return (
      <span
        className={`badge badge-xs gap-1 font-normal ${
          hasWarn
            ? 'badge-warning badge-outline'
            : 'badge-ghost border border-base-content/15 opacity-80'
        }`}
        title={tooltipParts.join(' — ')}
      >
        {hasWarn && <span className="h-1.5 w-1.5 rounded-full bg-warning" aria-hidden="true" />}
        <span>{primary}</span>
      </span>
    );
  };

  const slots: { slot: 'A' | 'B'; summary: string | null }[] = [
    { slot: 'A', summary: snapshotASummary },
    { slot: 'B', summary: snapshotBSummary },
  ];

  return (
    <header className="relative flex h-13 shrink-0 select-none items-center justify-between gap-3 border-b border-base-content/10 bg-base-100 px-5">
      <div data-tauri-drag-region aria-hidden="true" className="absolute inset-0 z-0" />
      <div className="pointer-events-none relative z-10 flex min-w-0 items-center gap-2 [&>*]:pointer-events-auto">
        <button
          type="button"
          className="btn btn-ghost btn-xs h-7 min-h-7 gap-1 px-2 text-xs opacity-80 hover:opacity-100"
          onClick={onClose}
        >
          <ArrowLeft size={13} aria-hidden="true" />
          <span>{t('glossy_skin.back_btn')}</span>
        </button>
        <span className="h-4 w-px bg-base-content/15" aria-hidden="true" />
        <Sparkles size={14} className="shrink-0 text-primary" aria-hidden="true" />
        <div className="flex min-w-0 items-center gap-2">
          <h2 className="truncate text-sm font-semibold">{folderName}</h2>
          <span className="text-xs opacity-35">/</span>
          <span className="shrink-0 text-xs opacity-65">{t('glossy_skin.title')}</span>
          {renderActiveBadge()}
          {renderProfileBadge()}
        </div>
      </div>
      <div className="pointer-events-none relative z-10 flex items-center gap-2 [&>*]:pointer-events-auto">
        {plan &&
          !plan.has_own_face_diffuse &&
          (!plan.mod_profile ||
            plan.mod_profile.entity_kind === 'humanoid_full' ||
            plan.mod_profile.entity_kind === 'humanoid_headless' ||
            plan.mod_profile.entity_kind === 'humanoid_partial_body' ||
            plan.mod_profile.entity_kind === 'lod_companion') &&
          onDownloadFace && (
            <button
              type="button"
              disabled={downloadingFace || busy}
              className="btn btn-accent btn-sm h-8 min-h-8 gap-1.5"
              onClick={onDownloadFace}
            >
              {downloadingFace ? (
                <Loader2 size={13} className="animate-spin" aria-hidden="true" />
              ) : (
                <Download size={13} aria-hidden="true" />
              )}
              <span>
                {downloadingFace
                  ? t('glossy_skin.downloading_face')
                  : t('glossy_skin.download_face')}
              </span>
            </button>
          )}
        <div className="inline-flex items-center gap-0.5 rounded-xl border border-base-content/10 bg-base-200/50 p-0.5">
          <button
            type="button"
            className="btn btn-ghost btn-xs h-7 min-h-7 px-2"
            disabled={!canUndo || busy}
            title={t('glossy_skin.undo')}
            aria-label={t('glossy_skin.undo')}
            onClick={onUndo}
          >
            <Undo2 size={13} aria-hidden="true" />
          </button>
          <button
            type="button"
            className="btn btn-ghost btn-xs h-7 min-h-7 px-2"
            disabled={!canRedo || busy}
            title={t('glossy_skin.redo')}
            aria-label={t('glossy_skin.redo')}
            onClick={onRedo}
          >
            <Redo2 size={13} aria-hidden="true" />
          </button>
        </div>

        <div ref={compareRef} className="relative">
          <button
            type="button"
            aria-expanded={compareOpen}
            className={`btn btn-sm h-8 min-h-8 gap-1.5 ${
              compareOriginal || activeSlot
                ? 'btn-accent'
                : 'btn-ghost border border-base-content/15'
            }`}
            onClick={() => setCompareOpen((prev) => !prev)}
          >
            <Columns2 size={13} aria-hidden="true" />
            <span>{t('glossy_skin.compare_menu')}</span>
            <ChevronDown size={12} aria-hidden="true" />
          </button>
          {compareOpen && (
            <div className="absolute right-0 z-30 mt-1.5 flex w-64 flex-col gap-2 rounded-2xl border border-base-content/15 bg-base-100 p-3 text-xs shadow-xl">
              <button
                type="button"
                className={`btn btn-sm h-8 min-h-8 w-full justify-between ${
                  compareOriginal ? 'btn-warning' : 'btn-ghost border border-base-content/10'
                }`}
                onClick={() => {
                  onToggleCompareOriginal();
                  setCompareOpen(false);
                }}
              >
                <span className="inline-flex items-center gap-1.5">
                  <Eye size={13} aria-hidden="true" />
                  {compareOriginal
                    ? t('glossy_skin.compare_edited')
                    : t('glossy_skin.peek_original')}
                </span>
                <kbd className="kbd kbd-xs font-mono">{t('glossy_skin.compare_key_space')}</kbd>
              </button>
              <div className="divider my-0 text-[10px] opacity-50">
                {t('glossy_skin.compare_ab_divider')}
              </div>
              {slots.map(({ slot, summary }) => (
                <div
                  key={slot}
                  className={`flex items-center justify-between gap-2 rounded-xl border px-2.5 py-2 ${
                    activeSlot === slot
                      ? 'border-accent/50 bg-accent/10'
                      : 'border-base-content/10 bg-base-200/35'
                  }`}
                >
                  <div className="min-w-0">
                    <div className="text-[11px] font-semibold">
                      {t('glossy_skin.compare_slot_label', { slot })}
                    </div>
                    <div className="truncate text-[10px] opacity-65">
                      {summary ?? t('glossy_skin.compare_slot_empty')}
                    </div>
                  </div>
                  <div className="flex shrink-0 items-center gap-1">
                    {summary && (
                      <button
                        type="button"
                        disabled={busy}
                        className="btn btn-outline btn-xs h-6 min-h-6 px-2"
                        onClick={() => {
                          onLoadSlot(slot);
                          setCompareOpen(false);
                        }}
                      >
                        {t('glossy_skin.compare_load_slot')}
                      </button>
                    )}
                    <button
                      type="button"
                      disabled={busy}
                      className="btn btn-primary btn-xs h-6 min-h-6 px-2"
                      onClick={() => onSaveSlot(slot)}
                    >
                      {t('glossy_skin.compare_save_slot')}
                    </button>
                  </div>
                </div>
              ))}
            </div>
          )}
        </div>

        <button
          type="button"
          className={`btn btn-sm h-8 min-h-8 gap-1.5 ${show3dPreview ? 'btn-primary' : 'btn-ghost border border-base-content/15'}`}
          onClick={onToggle3dPreview}
        >
          <Box size={14} aria-hidden="true" />
          {t('glossy_skin.preview_3d')}
        </button>
        <button
          type="button"
          className="btn btn-ghost btn-sm h-8 min-h-8 px-2.5 text-xs font-medium"
          onClick={onClose}
        >
          {t('actions.close')}
        </button>
        <WindowControls />
      </div>
    </header>
  );
}
