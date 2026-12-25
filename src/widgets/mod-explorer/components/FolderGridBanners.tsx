import { FolderOpen, AlertTriangle, PowerOff } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { openRenameConfirmationDialog } from '@/features/workspace-runtime';
import WorkspaceSourceUnavailableBanner from './WorkspaceSourceUnavailableBanner';
import { useAppStore } from '@/app/store';

export interface FolderGridBannersProps {
  isLoading: boolean;
  isError: boolean;
  isFlatModRoot: boolean;
  selfIsEnabled: boolean;
  selfReasons: string[];
  isMobile: boolean;
  isPreviewOpen: boolean;
  currentPath: string[];
  setMobilePane: (pane: 'sidebar' | 'grid' | 'details') => void;
  togglePreview: () => void;
  handleToggleSelf: (enabled: boolean) => void;
  /** Display name of nearest disabled ancestor — null when not locked */
  ancestorDisabledBy: string | null;
  /** Explicitly enable the disabled parent shown in this notice. */
  onOpenEnableParentDialog: () => void;
  diskSourceUnavailableMessage: string | null;
  mutationsDisabled: boolean;
}

export default function FolderGridBanners({
  isLoading,
  isError,
  isFlatModRoot,
  selfIsEnabled,
  selfReasons,
  isMobile,
  isPreviewOpen,
  currentPath,
  setMobilePane,
  togglePreview,
  handleToggleSelf,
  ancestorDisabledBy,
  onOpenEnableParentDialog,
  diskSourceUnavailableMessage,
  mutationsDisabled,
}: FolderGridBannersProps) {
  const { t } = useTranslation(['grid', 'folder_grid']);
  const activeGameId = useAppStore((state) => state.activeGameId);
  const renameConfirmationsByGame = useAppStore((state) => state.renameConfirmationsByGame);
  const renameConfirmations = activeGameId ? (renameConfirmationsByGame[activeGameId] ?? []) : [];

  if (isLoading || isError) {
    return null;
  }

  const isObjectLevel = currentPath.length === 1;
  const hasNotices = Boolean(
    diskSourceUnavailableMessage ||
    renameConfirmations.length > 0 ||
    ancestorDisabledBy ||
    (isFlatModRoot && !selfIsEnabled),
  );

  if (!hasNotices) {
    return null;
  }

  return (
    <div
      className="folder-grid-notices relative z-20 shrink-0 px-4 pt-3"
      data-testid="folder-grid-notices"
    >
      {diskSourceUnavailableMessage && (
        <WorkspaceSourceUnavailableBanner message={diskSourceUnavailableMessage} />
      )}

      {renameConfirmations.length > 0 && (
        <div
          className="mb-3 flex items-center gap-2 rounded-lg border border-info/30 bg-info/10 px-3 py-2"
          role="status"
          data-testid="rename-confirmation-banner"
        >
          <AlertTriangle size={16} className="shrink-0 text-info" />
          <span className="flex-1 text-xs text-info">
            {t('folder_grid:rename_confirmation.banner', {
              count: renameConfirmations.length,
            })}
          </span>
          <button className="btn btn-xs btn-info" onClick={openRenameConfirmationDialog}>
            {t('folder_grid:rename_confirmation.review')}
          </button>
        </div>
      )}

      {/* This stays in document flow: sticky notices can sit below the global top bar. */}
      {ancestorDisabledBy && (
        <div className="mb-3 flex items-center gap-2 rounded-lg border border-base-content/10 bg-base-200/80 px-3 py-2">
          <PowerOff size={14} className="shrink-0 text-base-content/60" />
          <div className="flex-1 min-w-0">
            <p className="truncate text-xs font-medium text-base-content/75">
              {isObjectLevel
                ? t('banners.parent_disabled_object_title')
                : t('banners.parent_disabled_title', { name: ancestorDisabledBy })}
            </p>
          </div>
          <button
            className="btn btn-xs shrink-0 btn-ghost"
            disabled={mutationsDisabled}
            onClick={onOpenEnableParentDialog}
          >
            {t('banners.enable_parent_btn')}
          </button>
        </div>
      )}

      {/* ── Flat Mod Root Banner (ONLY when disabled) ─────────────────────── */}
      {isFlatModRoot && !selfIsEnabled && (
        <div className="mb-3 flex flex-col gap-2.5 rounded-lg border border-base-content/10 bg-base-200/80 px-3 py-2.5 md:flex-row md:items-center md:justify-between">
          <div className="min-w-0 flex-1">
            <div className="flex items-center gap-2">
              <FolderOpen className="shrink-0 text-base-content/50" size={16} aria-hidden="true" />
              <h3 className="truncate text-xs font-semibold text-base-content">
                {t('banners.flat_mod_title')}
              </h3>
            </div>
            <p className="mt-0.5 text-xs text-base-content/65">{t('banners.flat_mod_desc')}</p>
            {selfReasons.length > 0 && (
              <details className="mt-1.5">
                <summary className="cursor-pointer select-none text-[11px] text-base-content/55 hover:text-base-content/80">
                  {t('banners.technical_details')}
                </summary>
                <div className="mt-1.5 flex flex-wrap gap-1.5">
                  {selfReasons.map((reason, i) => (
                    <span
                      key={i}
                      className="rounded border border-base-content/5 bg-base-300 px-2 py-0.5 font-mono text-[10px] text-base-content/60"
                    >
                      {reason}
                    </span>
                  ))}
                </div>
              </details>
            )}
          </div>

          <div className="flex shrink-0 items-center gap-2 whitespace-nowrap">
            <button
              className="btn btn-xs btn-success"
              disabled={mutationsDisabled}
              onClick={() => handleToggleSelf(true)}
            >
              {t('banners.enable_mod')}
            </button>
            {(isMobile || !isPreviewOpen) && (
              <button
                className="btn btn-xs btn-ghost border border-base-content/15"
                onClick={() => {
                  if (isMobile) {
                    setMobilePane('details');
                  } else if (!isPreviewOpen) {
                    togglePreview();
                  }
                }}
              >
                {t('banners.view_details')}
              </button>
            )}
          </div>
        </div>
      )}
    </div>
  );
}
