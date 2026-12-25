import { Loader2, RotateCcw } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { GlossyPreviewPlan } from '@/shared/api/tauri/bindings.gen';
import type { StudioTab } from './studioConstants';

interface StudioFooterProps {
  activeTab: StudioTab;
  plan: GlossyPreviewPlan | null;
  busy: boolean;
  isRestoreNormal: boolean;
  isPrimaryDisabled: boolean;
  primaryLabel: string;
  variantMode: boolean;
  variantHotkey: string;
  hasActiveSavedVariant: boolean;
  hasSavedVariants: boolean;
  onChangeVariantMode: (value: boolean) => void;
  onChangeVariantHotkey: (value: string) => void;
  onRevert: () => void;
  onApply: () => void;
}

export function StudioFooter({
  activeTab,
  plan,
  busy,
  isRestoreNormal,
  isPrimaryDisabled,
  primaryLabel,
  variantMode,
  variantHotkey,
  hasActiveSavedVariant,
  hasSavedVariants,
  onChangeVariantMode,
  onChangeVariantHotkey,
  onRevert,
  onApply,
}: StudioFooterProps) {
  const { t } = useTranslation('common');

  const hidePrimaryOnTab =
    activeTab === 'parts_keys' ||
    activeTab === 'fix_tools' ||
    (activeTab === 'body_shape' && !hasActiveSavedVariant);
  if (hidePrimaryOnTab) {
    return (
      <footer className="flex shrink-0 items-center justify-between border-t border-base-content/10 bg-base-100/95 px-5 py-3">
        <span className="text-xs opacity-70">
          {activeTab === 'parts_keys'
            ? t('glossy_skin.parts_footer_hint')
            : activeTab === 'fix_tools'
              ? t('glossy_skin.doctor_footer_hint')
              : t('glossy_skin.body_decoupled_hint')}
        </span>
      </footer>
    );
  }

  return (
    <footer className="flex shrink-0 flex-wrap items-center justify-between gap-3 border-t border-base-content/10 bg-base-100/95 px-5 py-3">
      <div className="flex flex-wrap items-center gap-3">
        <span className="inline-flex items-center gap-1.5 text-xs opacity-75">
          <span
            aria-hidden="true"
            className={`h-2 w-2 rounded-full ${plan?.has_any_backup ? 'bg-success' : 'bg-base-content/30'}`}
          />
          {plan?.has_any_backup
            ? t('glossy_skin.backup_active')
            : t('glossy_skin.auto_backup_ready')}
        </span>
        {!isRestoreNormal &&
          !hasSavedVariants &&
          !hasActiveSavedVariant &&
          plan &&
          plan.entries.length > 0 && (
            <div className="flex items-center gap-2 text-xs">
              <label className="flex cursor-pointer items-center gap-1.5 opacity-80 hover:opacity-100">
                <input
                  type="checkbox"
                  className="toggle toggle-primary toggle-xs"
                  checked={variantMode}
                  disabled={busy}
                  onChange={(e) => onChangeVariantMode(e.target.checked)}
                />
                <span>{t('glossy_skin.variant_mode_label')}</span>
              </label>
              {variantMode && (
                <input
                  type="text"
                  value={variantHotkey}
                  disabled={busy}
                  aria-label={t('glossy_skin.variant_hotkey_label')}
                  placeholder="ctrl alt g"
                  className="input input-bordered input-xs h-6 w-28 px-2 font-mono text-[11px]"
                  onChange={(e) => onChangeVariantHotkey(e.target.value)}
                />
              )}
            </div>
          )}
      </div>
      <div className="flex items-center gap-2">
        {plan?.has_any_backup && !isRestoreNormal && (
          <button
            type="button"
            className="btn btn-ghost btn-sm gap-1.5 text-error"
            disabled={busy}
            onClick={onRevert}
          >
            <RotateCcw size={13} aria-hidden="true" />
            {t('glossy_skin.restore_normal')}
          </button>
        )}
        <button
          type="button"
          className={`btn btn-sm gap-1.5 px-4 ${isRestoreNormal ? 'btn-neutral' : 'btn-primary'}`}
          disabled={isPrimaryDisabled}
          onClick={onApply}
        >
          {busy && <Loader2 size={14} className="animate-spin" aria-hidden="true" />}
          {primaryLabel}
        </button>
      </div>
    </footer>
  );
}
